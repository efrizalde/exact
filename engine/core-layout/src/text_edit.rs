use super::*;
use alloc::collections::BTreeMap;
use core::{fmt, ops::Deref};
use exact_core::layout_seam::Collapsed;

const BYTES_PER_EDIT: usize = 4096;

#[derive(Clone, Default)]
pub(super) enum DriverText {
    #[default]
    Empty,
    /// Unsummarized text stored in one shared `Rc<str>` allocation.
    Plain(Rc<str>),
    Summarized(Rc<TextData>),
}

pub(super) struct TextData {
    value: String,
    /// One entry for each distinct line length. At P scalars there are at most
    /// sqrt(2P) nonzero distinct lengths, plus the empty line.
    lengths: Box<[(usize, usize)]>,
    /// The text's length as `white-space: nowrap` joins it.
    collapsed: usize,
}

impl Deref for DriverText {
    type Target = str;

    fn deref(&self) -> &str {
        match self {
            Self::Empty => "",
            Self::Plain(value) => value,
            Self::Summarized(data) => data.value.as_str(),
        }
    }
}

impl fmt::Debug for DriverText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl DriverText {
    pub(super) fn from_owned(value: String) -> Self {
        if value.is_empty() {
            Self::Empty
        } else {
            Self::Plain(Rc::from(value))
        }
    }

    async fn summarize(&self, slices: &LayoutCheckpoints) -> Result<Option<Self>, CoreFault> {
        let Self::Plain(value) = self else {
            return Ok(None);
        };
        let mut copy = TextCopy::new(value.len(), true)?;
        loop {
            slices.charge().await;
            if copy.advance(value) {
                return Ok(Some(copy.finish()));
            }
        }
    }

    #[cfg(test)]
    fn summary(&self) -> Option<&TextData> {
        match self {
            Self::Summarized(data) => Some(data),
            Self::Empty | Self::Plain(_) => None,
        }
    }

    #[cfg(test)]
    fn summary_lengths(&self) -> &[(usize, usize)] {
        self.summary().map_or(&[], |data| &data.lengths)
    }

    /// The hostless grid's measurement from the retained summary, in work bounded by its
    /// distinct line lengths: `None` where the text keeps no summary.
    pub(super) fn measure(
        &self,
        source: &TextSource,
        font: exact_core::layout_seam::MeasureFont<'_>,
        width: i32,
    ) -> Option<Result<exact_core::layout_seam::Measurement, CoreFault>> {
        let Self::Summarized(data) = self else {
            return None;
        };
        if data.lengths.is_empty() || !source.uses_default_grid() {
            return None;
        }
        // d distinct nonempty lengths require at least d(d+1)/2 scalars.
        // In the product's 1 MiB envelope this visits at most 1,448 entries.
        Some(exact_core::layout_seam::Monospace::summarized(
            &data.lengths,
            data.collapsed,
            font,
            width,
        ))
    }
}

#[cfg(debug_assertions)]
pub(super) struct MountIdentity {
    pub parent: Option<SlotId>,
    pub kind: LayoutKind,
    pub style: ComputedStyle,
    pub space: Option<Constraints>,
}

pub(super) struct TextEdit {
    #[cfg(debug_assertions)]
    pub(super) call: &'static str,
    #[cfg(debug_assertions)]
    slot: SlotId,
    #[cfg(debug_assertions)]
    input: (usize, usize),
    #[cfg(debug_assertions)]
    pub(super) mount: Option<Box<MountIdentity>>,
    compared: usize,
    copy: Option<Box<TextCopy>>,
}

struct TextCopy {
    value: String,
    histogram: Option<Histogram>,
}

#[derive(Default)]
struct Histogram {
    pending: BTreeMap<usize, usize>,
    line_length: usize,
    lengths: Vec<(usize, usize)>,
    collapsed: Collapsed,
}

impl Histogram {
    fn push(&mut self, part: &str) {
        self.collapsed.push(part);
        let mut rest = part;
        while let Some((line, tail)) = rest.split_once('\n') {
            self.line_length += line.chars().count();
            *self.pending.entry(self.line_length).or_default() += 1;
            self.line_length = 0;
            rest = tail;
        }
        self.line_length += rest.chars().count();
    }

    fn finish_input(&mut self) {
        *self.pending.entry(self.line_length).or_default() += 1;
        self.lengths = Vec::with_capacity(self.pending.len());
    }

    fn compact(&mut self) -> bool {
        for _ in 0..128 {
            let Some(entry) = self.pending.pop_first() else {
                break;
            };
            self.lengths.push(entry);
        }
        self.pending.is_empty()
    }
}

impl TextCopy {
    fn new(len: usize, grid: bool) -> Result<Self, CoreFault> {
        let mut value = String::new();
        value.try_reserve_exact(len)?;
        Ok(Self {
            value,
            histogram: grid.then(Histogram::default),
        })
    }

    fn advance(&mut self, value: &str) -> bool {
        let start = self.value.len();
        if start == value.len() {
            return self.histogram.as_mut().unwrap().compact();
        }
        let end = value.floor_char_boundary((start + BYTES_PER_EDIT).min(value.len()));
        let part = &value[start..end];
        self.value.push_str(part);
        if let Some(histogram) = &mut self.histogram {
            histogram.push(part);
            if end == value.len() {
                histogram.finish_input();
            }
            return false;
        }
        end == value.len()
    }

    fn finish(self) -> DriverText {
        let Some(h) = self.histogram else {
            return DriverText::from_owned(self.value);
        };
        DriverText::Summarized(Rc::new(TextData {
            value: self.value,
            lengths: h.lengths.into_boxed_slice(),
            collapsed: h.collapsed.length(),
        }))
    }
}

impl TextEdit {
    pub(super) fn poll(
        pending: &mut Option<Self>,
        _call: &'static str,
        _slot: SlotId,
        value: &str,
        previous: Option<&DriverText>,
        grid: bool,
    ) -> Result<core::task::Poll<Option<DriverText>>, CoreFault> {
        use core::task::Poll;
        if pending.is_none() && value.len() <= BYTES_PER_EDIT {
            if previous.is_some_and(|old| &**old == value) {
                return Ok(Poll::Ready(None));
            }
            if value.is_empty() {
                return Ok(Poll::Ready(Some(DriverText::Empty)));
            }
            return Ok(Poll::Ready(Some(DriverText::Plain(Rc::from(value)))));
        }
        #[cfg(debug_assertions)]
        let input = (value.as_ptr() as usize, value.len());
        let edit = pending.get_or_insert_with(|| Self {
            #[cfg(debug_assertions)]
            call: _call,
            #[cfg(debug_assertions)]
            slot: _slot,
            #[cfg(debug_assertions)]
            input,
            #[cfg(debug_assertions)]
            mount: None,
            compared: 0,
            copy: None,
        });
        #[cfg(debug_assertions)]
        {
            assert_eq!(
                edit.call, _call,
                "text edit must finish before another call"
            );
            assert_eq!(
                (edit.slot, edit.input),
                (_slot, input),
                "text edit arguments changed"
            );
        }
        if edit.copy.is_none() {
            let compare = previous.filter(|old| old.len() == value.len());
            if let Some(old) = compare {
                let start = edit.compared;
                let end = (start + BYTES_PER_EDIT).min(value.len());
                if value.as_bytes()[start..end] == old.as_bytes()[start..end] {
                    edit.compared = end;
                    if end == value.len() {
                        *pending = None;
                        return Ok(Poll::Ready(None));
                    }
                    return Ok(Poll::Pending);
                }
            }
            let copy = match TextCopy::new(value.len(), grid) {
                Ok(copy) => copy,
                Err(fault) => {
                    *pending = None;
                    return Err(fault);
                }
            };
            edit.copy = Some(Box::new(copy));
            if compare.is_some() {
                return Ok(Poll::Pending);
            }
        }
        if edit.copy.as_mut().unwrap().advance(value) {
            let copy = pending.take().unwrap().copy.unwrap();
            return Ok(Poll::Ready(Some(copy.finish())));
        }
        Ok(Poll::Pending)
    }

    pub(super) fn retire(self, arena: &FragmentArena) {
        if let Some(copy) = self.copy {
            if let Some(histogram) = copy.histogram {
                arena.retire_values(histogram.pending);
            }
        }
    }
}

impl CoreLayoutDriver {
    /// Captions and other unmeasured text only acquire a grid summary once
    /// promoted to measured text. The flush can yield while preparing it.
    pub(super) async fn summarize_measured_text(
        &mut self,
        slices: &LayoutCheckpoints,
    ) -> Result<(), CoreFault> {
        if !self.measurer.borrow().uses_default_grid() {
            return Ok(());
        }
        for index in 0..self.releafed.len() {
            slices.charge().await;
            let id = self.releafed[index];
            let Some(meta) = self.nodes.find(&slot_key(id)) else {
                continue;
            };
            if meta.is_caption || !self.keeps_line_lengths(meta.kind, &meta.style) {
                continue;
            }
            let Some(text) = meta.text.summarize(slices).await? else {
                continue;
            };
            let key = meta.key.ok_or(CoreFault::StaleSlot)?;
            let (leaf, first_line) =
                self.make_leaf(id, meta.kind, &meta.style, &text, meta.markdown);
            self.save_meta(id);
            self.job.txn_set_leaf(key, Some(leaf));
            let meta = self.nodes.find_mut(&slot_key(id)).unwrap();
            meta.text = text;
            meta.first_line = Some(first_line);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
