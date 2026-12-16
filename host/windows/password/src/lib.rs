//! The live text stays in a shared Document. Only the app receives its edits.
use exact_windows_editor::{Document, Edit, Field, Refused};
use std::ops::Range;

#[cfg(windows)]
mod focus;
#[cfg(windows)]
mod provider;
#[cfg(windows)]
pub use {focus::Focus, provider::Element};

pub struct Password {
    document: Document,
}

pub struct Mask {
    pub text: String,
    pub selection: Range<usize>,
}

impl Password {
    pub fn new(field: Field, displayed: u64, text: &str, limit: usize) -> Result<Self, Refused> {
        let mut document = Document::new(field, displayed, text)?.with_limit(limit);
        document.select(document.units()..document.units())?;
        Ok(Self { document })
    }

    pub fn set_limit(&mut self, units: usize) {
        self.document.set_limit(units);
    }

    pub fn select(&mut self, at: Range<usize>) -> Result<(), Refused> {
        let mut valid = self
            .document
            .grapheme_starts()
            .chain([self.document.units()]);
        if !valid.any(|p| p == at.start) || (!at.is_empty() && !valid.any(|p| p == at.end)) {
            return Err(Refused::Position);
        }
        drop(valid);
        self.document.select(at)
    }

    /// Hit tests address bullets. Resolve both endpoints against the
    /// same grapheme sequence used by the painter.
    pub fn select_mask(&mut self, range: Range<usize>) -> Result<(), Refused> {
        let mut starts = self
            .document
            .grapheme_starts()
            .chain([self.document.units()]);
        let start = starts.nth(range.start).ok_or(Refused::Position)?;
        let end = match range.end.checked_sub(range.start) {
            Some(0) => start,
            Some(n) => starts.nth(n - 1).ok_or(Refused::Position)?,
            None => return Err(Refused::Position),
        };
        drop(starts);
        self.document.select(start..end)
    }

    pub fn type_character(&mut self, ch: char, count: u16) -> Result<Option<Edit>, Refused> {
        let mut bytes = [0; 4];
        let text = self.document.typed_text(ch, count, &mut bytes);
        self.insert(&text)
    }

    pub fn insert(&mut self, text: &str) -> Result<Option<Edit>, Refused> {
        self.replace(self.document.selection(), text)
    }

    pub fn delete(&mut self, forward: bool) -> Result<Option<Edit>, Refused> {
        self.delete_key(forward, false, 1)
    }

    pub fn delete_key(
        &mut self,
        forward: bool,
        word: bool,
        count: u16,
    ) -> Result<Option<Edit>, Refused> {
        let mut at = self.document.selection();
        if !word {
            at = self.document.repeated_deletion(forward, count)?;
        } else if at.is_empty() || count > 1 {
            // A private code counts as one word.
            if forward {
                at.end = self.document.units();
            } else {
                at.start = 0;
            }
        }
        self.replace(at, "")
    }

    fn replace(&mut self, at: Range<usize>, text: &str) -> Result<Option<Edit>, Refused> {
        let edit = self.document.replace(at, text)?;
        self.document.align_caret();
        Ok(edit)
    }

    pub fn mask(&self) -> Mask {
        let at = self.document.selection();
        let mut selection = 0..0;
        let mut text = String::new();
        for start in self.document.grapheme_starts() {
            selection.start += usize::from(start < at.start);
            selection.end += usize::from(start < at.end);
            text.push('•');
        }
        Mask { text, selection }
    }
}
