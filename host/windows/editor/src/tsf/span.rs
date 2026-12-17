//! Text clients keep offsets in the live document, without retaining its contents.
use super::*;
use std::rc::Weak;

#[derive(Clone, Copy)]
struct Ends {
    start: usize,
    end: usize,
    document: bool,
}

pub struct Span(Rc<Cell<Ends>>);

impl Span {
    pub fn range(&self) -> Range<usize> {
        let ends = self.0.get();
        ends.start..ends.end
    }

    pub fn is_document(&self) -> bool {
        self.0.get().document
    }
}

#[derive(Default)]
pub(super) struct Spans(Vec<Weak<Cell<Ends>>>);

impl Spans {
    fn edit(&mut self, edit: &Edit) {
        if self.0.is_empty() {
            return;
        }
        let old = &edit.replaced;
        let next = old.start + edit.inserted.encode_utf16().count();
        let shift = |p: usize| p.saturating_sub(old.end) + next;
        self.0.retain(|weak| {
            let Some(span) = weak.upgrade() else {
                return false;
            };
            let mut ends = span.get();
            // An insertion on either outside edge stays outside the range.
            // A collapsed insertion point follows the inserted text.
            if ends.document {
                ends.end = shift(ends.end);
            } else if ends.start == ends.end && old.contains(&ends.start) {
                ends.start = next;
                ends.end = next;
            } else if ends.start >= old.end {
                ends.start = shift(ends.start);
                ends.end = shift(ends.end);
            } else if ends.end > old.start {
                ends.start = ends.start.min(old.start);
                ends.end = shift(ends.end);
            }
            span.set(ends);
            true
        });
    }
}

#[derive(Clone, Copy)]
pub enum SpanUnit {
    Character,
    Word,
    Line,
    Paragraph,
    Document,
}

impl Store {
    pub(super) fn record_edit(&self, edit: Edit) {
        self.spans.borrow_mut().edit(&edit);
        self.edits.borrow_mut().push(edit);
    }

    /// The document range includes future insertions at both edges.
    pub fn track(&self, range: Option<Range<usize>>) -> Result<Span> {
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        let document = range.is_none();
        let range = range.unwrap_or(0..doc.units());
        doc.chars(&range).map_err(position)?;
        let span = Span(Rc::new(Cell::new(Ends {
            start: range.start,
            end: range.end,
            document,
        })));
        let spans = &mut self.spans.borrow_mut().0;
        if spans.len() == spans.capacity() {
            spans.retain(|s| s.strong_count() != 0);
        }
        spans.push(Rc::downgrade(&span.0));
        Ok(span)
    }

    pub fn span_text(&self, range: Range<usize>, max: i32) -> Result<Vec<u16>> {
        require(max >= -1)?;
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        let chars = doc.chars(&range).map_err(position)?;
        let end = doc
            .text
            .utf16_cu_to_char(range.start + range.len().min(max as usize));
        Ok(doc
            .text
            .slice(chars.start..end)
            .chunks()
            .flat_map(str::encode_utf16)
            .collect())
    }

    pub fn caret_offset(&self) -> usize {
        self.active_end(&self.selection())
    }

    pub fn select_span(&self, range: Range<usize>) -> Result<()> {
        let revision = self.document.borrow().revision();
        self.finish_appends()?;
        if self.lock.get() != 0
            || self.is_composing()
            || self.document.borrow().revision() != revision
        {
            return Err(TS_E_SYNCHRONOUS.into());
        }
        self.service_write(|| {
            let before = self.selection();
            self.document
                .borrow_mut()
                .select(range.clone())
                .map_err(position)?;
            self.stop_group();
            self.style.set(caret());
            self.trailing.set(false);
            self.column.take();
            self.reveal.set(Reveal::Caret);
            self.notify(None, before != range)
        })
    }

    pub fn reveal_span(&self, range: Range<usize>, top: bool) -> Result<()> {
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        doc.chars(&range).map_err(position)?;
        let at = if top || range.is_empty() {
            range.start
        } else {
            doc.adjacent(range.end, false).map_err(position)?
        };
        self.reveal.set(Reveal::Text(at, top));
        Ok(())
    }

    /// Return the UTF-16 position and the signed number of graphemes moved.
    /// Set expand when the destination must still contain a character.
    pub fn span_characters(&self, at: usize, count: i32, expand: bool) -> Result<(usize, i32)> {
        self.document
            .try_borrow()
            .map_err(|_| TS_E_SYNCHRONOUS)?
            .characters(at, count, expand)
            .map_err(position)
    }

    pub fn span_step(&self, at: usize, unit: SpanUnit, forward: bool) -> Result<usize> {
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        let ch = doc.chars(&(at..at)).map_err(position)?.start;
        if forward && at == doc.units() || !forward && at == 0 {
            return Ok(at);
        }
        match unit {
            SpanUnit::Character => doc.adjacent(at, forward).map_err(position),
            SpanUnit::Word => {
                drop(doc);
                self.word_steps(at, forward, 1)
            }
            SpanUnit::Line | SpanUnit::Paragraph => {
                let line = doc.text.char_to_line(if forward { ch } else { ch - 1 });
                if matches!(unit, SpanUnit::Line) {
                    if let Some(view) = self.painted_layout() {
                        if let Some(stop) = view.line_stop(line, at, forward)? {
                            return Ok(stop);
                        }
                    }
                }
                let target = doc.text.line_to_char(line + usize::from(forward));
                Ok(doc.text.char_to_utf16_cu(target))
            }
            SpanUnit::Document => Ok(if forward { doc.units() } else { 0 }),
        }
    }

    pub fn span_at(&self, point: POINT) -> Result<usize> {
        self.with_layout(|l| Ok(l.hit(point, GXFPF_NEAREST | GXFPF_ROUND_NEAREST)?.at))
    }

    pub fn visible_spans(&self) -> Result<Vec<Range<usize>>> {
        let Some(view) = self.painted_layout().filter(|_| self.visible()) else {
            let at = self.caret_offset();
            return Ok(std::iter::once(at..at).collect());
        };
        view.visible_spans()
    }

    pub fn span_rects(&self, range: Range<usize>) -> Result<Vec<RECT>> {
        if range.is_empty() || !self.visible() {
            return Ok(Vec::new());
        }
        self.painted_layout()
            .map_or_else(|| Ok(Vec::new()), |view| view.span_rects(range))
    }
}
