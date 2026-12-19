//! A focused field owns its text on the window thread (LLP 1197 D2).
use ropey::Rope;
#[cfg(any(windows, feature = "markdown"))]
use ropey::RopeSlice;
use std::{borrow::Cow, ops::Range};

#[cfg(feature = "markdown")]
mod markdown;
#[cfg(windows)]
pub mod tsf;
#[cfg(feature = "markdown")]
pub use markdown::Markdown;

/// The range is relative to a hard paragraph, in UTF-16 units.
#[derive(Debug, PartialEq, Default)]
pub struct Decoration {
    pub range: Range<usize>,
    pub rgba: u32,
    pub italic: bool,
    pub bold: bool,
    pub strike: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Field {
    pub session: u64,
    pub generation: u64,
    pub node: u32,
}

// Input can be a password. Keep the inserted text out of diagnostics.
#[derive(Clone, Eq, PartialEq)]
pub struct Edit {
    pub field: Field,
    pub displayed: u64,
    pub revision: u64,
    pub replaced: Range<usize>,
    pub inserted: String,
    pub composing: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refused {
    Position,
    TooLong,
}

// A rope clone shares its unchanged leaves. The prefix and suffix are the
// UTF-16 units untouched by every splice, even if the IME moves its mark.
struct Baseline {
    text: Rope,
    selection: Range<usize>,
    prefix: usize,
    suffix: usize,
}

/// All positions are UTF-16 code units. Text services may split a surrogate
/// pair across read buffers, but neither a selection nor an edit can split it.
pub struct Document {
    field: Field,
    displayed: u64,
    revision: u64,
    text: Rope,
    #[cfg(feature = "markdown")]
    markdown: Option<markdown::Index>,
    selection: Range<usize>,
    marked: Option<Range<usize>>,
    baseline: Option<Baseline>,
    limit: usize,
}

#[cfg(any(windows, feature = "markdown"))]
fn content(line: RopeSlice<'_>) -> RopeSlice<'_> {
    let mut tail = line.chars_at(line.len_chars());
    if tail.prev() != Some('\n') {
        return line;
    }
    let breaks = 1 + usize::from(tail.prev() == Some('\r'));
    line.slice(..line.len_chars() - breaks)
}

impl Document {
    pub fn new(field: Field, displayed: u64, text: &str) -> Result<Self, Refused> {
        let text = Rope::from_str(text);
        if text.len_utf16_cu() > i32::MAX as usize {
            return Err(Refused::TooLong);
        }
        Ok(Self {
            field,
            displayed,
            revision: 0,
            text,
            #[cfg(feature = "markdown")]
            markdown: None,
            selection: 0..0,
            marked: None,
            baseline: None,
            limit: i32::MAX as usize,
        })
    }

    pub fn projection(&self, text: &str) -> Result<Self, Refused> {
        let mut display = Self::new(self.field, self.displayed, text)?;
        display.revision = self.revision;
        Ok(display)
    }

    pub fn with_limit(mut self, units: usize) -> Self {
        self.set_limit(units);
        self
    }

    pub fn set_limit(&mut self, units: usize) {
        self.limit = units.min(i32::MAX as usize);
    }

    pub fn units(&self) -> usize {
        self.text.len_utf16_cu()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }

    pub fn composition(&self) -> Option<Range<usize>> {
        // A Windows anchor can stay inside a replacement, even between
        // surrogate halves. Keep the anchor for the next edit but expose
        // only complete scalars to painting and text clients.
        let at = self.marked.as_ref()?;
        let floor = |p| self.text.char_to_utf16_cu(self.text.utf16_cu_to_char(p));
        let start = at.start + usize::from(floor(at.start) < at.start);
        Some(start..floor(at.end).max(start))
    }

    pub fn adjacent(&self, caret: usize, forward: bool) -> Result<usize, Refused> {
        self.characters(caret, if forward { 1 } else { -1 }, false)
            .map(|(at, _)| at)
    }

    // A nonempty range needs a character at its destination. A caret
    // or an endpoint can also land just past the last character.
    fn characters(&self, mut at: usize, count: i32, expand: bool) -> Result<(usize, i32), Refused> {
        let mut ch = self.chars(&(at..at))?.start;
        if count == 0 {
            return Ok((at, 0));
        }
        if count > 0 {
            let end = (!expand).then_some(self.units());
            return Ok(self
                .local_breaks(ch, 0)
                .chain(end)
                .filter(|&p| p > at)
                .take(count as usize)
                .fold((at, 0), |(_, n), p| (p, n + 1)));
        }

        // Start far enough back for the requested number of scalars.
        // Replay a stretch only if its safe restart included extra stops.
        let mut moved = 0;
        while at > 0 && moved != count {
            let left = count.abs_diff(moved) as usize;
            let cut = ch.saturating_sub(left - 1);
            let start =
                cut - exact_text::grapheme::restart_distance(self.text.chars_at(cut).reversed());
            let stops = self.breaks(start).take_while(|&p| p < at);
            if left == 1 {
                return Ok((stops.last().unwrap(), count));
            }
            let n = stops.count();
            if n > left {
                return Ok((self.breaks(start).nth(n - left).unwrap(), count));
            }
            ch = start;
            at = self.text.char_to_utf16_cu(start);
            moved -= n as i32;
        }
        Ok((at, moved))
    }

    fn local_breaks(&self, ch: usize, line: usize) -> impl Iterator<Item = usize> + '_ {
        let before = self.text.chars_at(ch).reversed().take(ch - line);
        self.breaks(ch - exact_text::grapheme::restart_distance(before))
    }

    /// A text service may leave a caret inside a grapheme. Choose its
    /// leading or trailing edge without moving the service selection.
    pub fn host_selection(&self, trailing: bool) -> Range<usize> {
        if !self.selection.is_empty() {
            return self.selection();
        }
        let edge = self.grapheme_edge(self.selection.end, trailing);
        edge..edge
    }

    // Windows can split one grapheme across several glyphs or even rows.
    fn grapheme_edge(&self, at: usize, trailing: bool) -> usize {
        if self.marked.is_some() || at == 0 || at == self.units() {
            return at;
        }
        let ch = self.text.utf16_cu_to_char(at);
        let line = self.text.line_to_char(self.text.char_to_line(ch));
        let mut start = at;
        for end in self.local_breaks(ch, line).chain([self.units()]) {
            if end >= at {
                return if trailing || at == end { end } else { start };
            }
            start = end;
        }
        at
    }

    /// A host splice can join the next grapheme. Move the caret without
    /// extending the reported text change.
    pub fn align_caret(&mut self) {
        self.selection = self.host_selection(true);
    }

    fn breaks(&self, start: usize) -> impl Iterator<Item = usize> + '_ {
        let mut state = exact_text::grapheme::GraphemeState::default();
        let mut p = self.text.char_to_utf16_cu(start);
        self.text.chars_at(start).filter_map(move |ch| {
            let at = p;
            p += ch.len_utf16();
            state.advance(ch).then_some(at)
        })
    }

    pub fn grapheme_starts(&self) -> impl Iterator<Item = usize> + '_ {
        self.breaks(0)
    }

    pub fn deletion(&self, forward: bool) -> Result<Range<usize>, Refused> {
        self.repeated_deletion(forward, 1)
    }

    fn deletion_start(&self, forward: bool, count: u16) -> (Range<usize>, usize) {
        let at = self.host_selection(!forward);
        let remaining = usize::from(count.max(1)) - usize::from(!at.is_empty());
        (at, remaining)
    }

    pub fn repeated_deletion(&self, forward: bool, count: u16) -> Result<Range<usize>, Refused> {
        let (mut at, remaining) = self.deletion_start(forward, count);
        if remaining == 0 {
            return Ok(at);
        }
        if forward {
            at.end = self.characters(at.end, remaining as i32, false)?.0;
        } else {
            at.start = self.characters(at.start, -(remaining as i32), false)?.0;
        }
        Ok(at)
    }

    pub fn select(&mut self, at: Range<usize>) -> Result<(), Refused> {
        self.chars(&at)?;
        self.selection = at;
        Ok(())
    }

    fn rejects_commit(&self) -> bool {
        self.baseline
            .as_ref()
            .is_some_and(|old| self.units() > self.limit.max(old.text.len_utf16_cu()))
    }

    /// Marked updates are unconditional. On an overlong commit, return the
    /// corrective splice and restore the selection before the composition.
    pub fn mark(&mut self, at: Option<Range<usize>>) -> Result<Option<Edit>, Refused> {
        if let Some(range) = &at {
            self.chars(range)?;
            if self.marked.is_none() {
                self.baseline = Some(Baseline {
                    text: self.text.clone(),
                    selection: self.selection(),
                    prefix: self.units(),
                    suffix: self.units(),
                });
            }
            self.marked = at;
            return Ok(None);
        }
        self.marked = None;
        let reject = self.rejects_commit();
        let Some(old) = self.baseline.take().filter(|_| reject) else {
            return Ok(None);
        };
        let len = old.text.len_utf16_cu();
        let start = old.text.utf16_cu_to_char(old.prefix);
        let end = old.text.utf16_cu_to_char(len - old.suffix);
        let original = old.text.slice(start..end).to_string();
        let edit = self.replace(old.prefix..self.units() - old.suffix, &original)?;
        self.selection = old.selection;
        Ok(edit)
    }

    fn chars(&self, at: &Range<usize>) -> Result<Range<usize>, Refused> {
        if at.start > at.end || at.end > self.units() {
            return Err(Refused::Position);
        }
        let index = |p| {
            let c = self.text.utf16_cu_to_char(p);
            (self.text.char_to_utf16_cu(c) == p)
                .then_some(c)
                .ok_or(Refused::Position)
        };
        let start = index(at.start)?;
        let end = if at.is_empty() { start } else { index(at.end)? };
        Ok(start..end)
    }

    pub fn read(&self, at: Range<usize>, out: &mut [u16]) -> Result<usize, Refused> {
        if at.start > at.end || at.end > self.units() {
            return Err(Refused::Position);
        }
        let start = self.text.utf16_cu_to_char(at.start);
        let skip = at.start - self.text.char_to_utf16_cu(start);
        let length = at.len().min(out.len());
        let mut encoded = self
            .text
            .slice(start..)
            .chunks()
            .flat_map(str::encode_utf16)
            .skip(skip);
        for slot in &mut out[..length] {
            *slot = encoded.next().ok_or(Refused::Position)?;
        }
        Ok(length)
    }

    // The range has already been validated. A lower limit never
    // truncates existing text or prevents the user from shortening it.
    fn available(&self, removed: usize) -> usize {
        let units = self.units();
        let limit = if self.marked.is_some() {
            i32::MAX as usize
        } else {
            self.limit.max(units)
        };
        limit - (units - removed)
    }

    fn fits(&self, removed: usize, inserted: usize) -> bool {
        inserted <= self.available(removed)
    }

    /// A held key can arrive as one message. Expand only whole repeats.
    /// Always submit the first character to replace so that a refusal
    /// cannot turn into a deletion of the selection.
    pub fn typed_text<'a>(&self, ch: char, count: u16, bytes: &'a mut [u8; 4]) -> Cow<'a, str> {
        let text = ch.encode_utf8(bytes);
        if count > 1 {
            let room = self.available(self.selection.len()) / ch.len_utf16();
            let copies = room.min(usize::from(count));
            if copies > 1 {
                return Cow::Owned(text.repeat(copies));
            }
        }
        Cow::Borrowed(text)
    }

    pub fn replace(&mut self, at: Range<usize>, inserted: &str) -> Result<Option<Edit>, Refused> {
        let chars = self.chars(&at)?;
        let units = inserted.encode_utf16().count();
        if !self.fits(at.len(), units) {
            return Err(Refused::TooLong);
        }
        let end = at.start + units;
        if self.text.slice(chars.clone()) == inserted {
            self.selection = end..end;
            return Ok(None);
        }
        if let Some(old) = &mut self.baseline {
            old.prefix = old.prefix.min(at.start);
            old.suffix = old.suffix.min(self.text.len_utf16_cu() - at.end);
        }
        #[cfg(feature = "markdown")]
        let changed = self.markdown.as_mut().map(|index| {
            let lines = (
                self.text.char_to_line(chars.start),
                self.text.char_to_line(chars.end),
            );
            (index, lines)
        });
        self.text.remove(chars.clone());
        self.text.insert(chars.start, inserted);
        #[cfg(feature = "markdown")]
        if let Some((index, lines)) = changed {
            index.update(&self.text, lines);
        }
        self.selection = end..end;
        if let Some(mark) = &mut self.marked {
            // Windows keeps an interior anchor at its offset until the
            // replacement becomes shorter. An insertion at either end
            // grows the composition, including an empty one.
            let shift = |p: usize| {
                if p >= at.end {
                    end + (p - at.end)
                } else {
                    p.min(end)
                }
            };
            if mark.start > at.start {
                mark.start = shift(mark.start);
            }
            mark.end = shift(mark.end);
        }
        self.revision += 1;
        Ok(Some(Edit {
            field: self.field,
            displayed: self.displayed,
            revision: self.revision,
            replaced: at,
            inserted: inserted.into(),
            composing: self.marked.is_some(),
        }))
    }

    /// A false result leaves the write with the caller. Acknowledgments of
    /// intervening edits never replace a newer draft or the marked range.
    pub fn reconcile(
        &mut self,
        field: Field,
        displayed: u64,
        acknowledged: u64,
        text: &str,
    ) -> bool {
        if field != self.field
            || displayed <= self.displayed
            || acknowledged != self.revision
            || self.marked.is_some()
        {
            return false;
        }
        if self.text != text {
            let replacement = Rope::from_str(text);
            let end = replacement.len_utf16_cu();
            if end > i32::MAX as usize {
                return false;
            }
            self.text = replacement;
            #[cfg(feature = "markdown")]
            if self.markdown.is_some() {
                self.markdown = Some(markdown::Index::new(&self.text));
            }
            self.selection = end..end;
            self.revision += 1;
        }
        self.displayed = displayed;
        true
    }
}
