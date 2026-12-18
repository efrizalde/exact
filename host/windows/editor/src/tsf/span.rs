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

impl Document {
    // Count hard breaks up to the first paragraph with measured wraps
    // in the direction of travel. Never skip that paragraph.
    fn paragraph_steps(
        &self,
        line: usize,
        forward: bool,
        steps: usize,
        painted: Option<Range<usize>>,
    ) -> (usize, usize) {
        let from = line + usize::from(!forward);
        let target = if steps == 1 {
            line + usize::from(forward)
        } else if forward {
            // A final newline and the document end share one stop.
            let end = self.text.char_to_line(self.text.len_chars() - 1) + 1;
            let limit = painted.filter(|p| from < p.start).map_or(end, |p| p.start);
            (from + steps).min(limit)
        } else {
            let limit = painted.filter(|p| from > p.end).map_or(0, |p| p.end);
            from.saturating_sub(steps).max(limit)
        };
        let dest = self.text.line_to_char(target);
        (self.text.char_to_utf16_cu(dest), from.abs_diff(target))
    }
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

    /// Search UTF-16 blocks in order. The callback returns the offset of
    /// the first match in that direction, relative to the block.
    pub fn span_find(
        &self,
        mut at: Range<usize>,
        width: usize,
        backward: bool,
        mut find: impl FnMut(&[u16]) -> Option<usize>,
    ) -> Result<Option<Range<usize>>> {
        require(width != 0)?;
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        doc.chars(&at).map_err(position)?;
        if width > at.len() {
            return Ok(None);
        }
        // Overlap by width - 1 so each possible start belongs to one block.
        // For long terms, advance at least as far as the overlap.
        let capacity = at.len().min(4096.max(width) + width - 1);
        let mut block = vec![0; capacity];
        while at.len() >= width {
            let n = at.len().min(capacity);
            let base = if backward { at.end - n } else { at.start };
            doc.read(base..base + n, &mut block[..n])
                .map_err(position)?;
            if let Some(i) = find(&block[..n]) {
                require(i <= n - width)?;
                return Ok(Some(base + i..base + i + width));
            }
            let step = n - width + 1;
            if backward {
                at.end -= step;
            } else {
                at.start += step;
            }
        }
        Ok(None)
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
            self.place_caret(caret());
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

    pub fn span_paragraphs(&self, at: usize, count: i32, expand: bool) -> Result<(usize, i32)> {
        self.span_move(at, SpanUnit::Paragraph, count, expand)
    }

    pub fn span_lines(&self, at: usize, count: i32, expand: bool) -> Result<(usize, i32)> {
        self.span_move(at, SpanUnit::Line, count, expand)
    }

    /// Count only the units reached. A nonempty range needs one
    /// unit left at its destination for the caller to select.
    pub fn span_move(
        &self,
        mut at: usize,
        unit: SpanUnit,
        count: i32,
        expand: bool,
    ) -> Result<(usize, i32)> {
        match unit {
            SpanUnit::Character => return self.span_characters(at, count, expand),
            SpanUnit::Word => return self.span_words(at, count, expand),
            SpanUnit::Line | SpanUnit::Paragraph | SpanUnit::Document => {}
        }
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        let mut ch = doc.chars(&(at..at)).map_err(position)?.start;
        let forward = count > 0;
        let edge = if forward { doc.units() } else { 0 };
        if count == 0 || at == edge {
            return Ok((at, 0));
        }
        let view = match unit {
            SpanUnit::Document if expand && forward => return Ok((at, 0)),
            SpanUnit::Document => return Ok((edge, count.signum())),
            SpanUnit::Line => self.painted_layout(),
            _ => None,
        };
        let mut moved = 0;
        loop {
            let line = doc.text.char_to_line(if forward { ch } else { ch - 1 });
            let left = count.abs_diff(moved) as usize;
            let rows = match &view {
                Some(layout) => layout.line_steps(line, at, forward, left)?,
                None => None,
            };
            let (next, steps) = rows.unwrap_or_else(|| {
                let painted = view.as_ref().map(|v| v.paragraph_range());
                doc.paragraph_steps(line, forward, left, painted)
            });
            if expand && forward && next == edge {
                // A nonempty range must still cover a line after moving.
                if steps > 1 {
                    at = self.span_step(edge, unit, false)?;
                    moved += steps as i32 - 1;
                }
                break;
            }
            at = next;
            moved += count.signum() * steps as i32;
            if moved == count || at == edge {
                break;
            }
            ch = doc.text.utf16_cu_to_char(at);
        }
        Ok((at, moved))
    }

    pub fn span_step(&self, at: usize, unit: SpanUnit, forward: bool) -> Result<usize> {
        let count = if forward { 1 } else { -1 };
        self.span_move(at, unit, count, false).map(|(next, _)| next)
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
