//! ICU marks the digits, separators and decimal signs. Preserve the innermost
//! annotation so a group separator inside an integer splits it into two parts.

use crate::{FormatPart, NumberStyle};
use std::fmt;
use writeable::adapters::WithPart;
use writeable::{Part, PartsWrite};

pub(crate) fn tagged<T>(value: &'static str, writeable: T) -> WithPart<T> {
    WithPart {
        part: Part {
            category: "number",
            value,
        },
        writeable,
    }
}

pub(crate) struct NumberParts {
    pub(crate) parts: Vec<FormatPart>,
    current: &'static str,
}

impl NumberParts {
    pub(crate) fn new(style: &NumberStyle) -> Self {
        // Only the outer pattern's affixes lack an annotation.
        let current = match style {
            NumberStyle::Decimal => "literal",
            NumberStyle::Percent => "percentSign",
            NumberStyle::Currency { .. } => "currency",
        };
        Self {
            parts: Vec::new(),
            current,
        }
    }

    fn push(&mut self, part_type: &'static str, value: &str) {
        if value.is_empty() {
            return;
        }
        if let Some(last) = self.parts.last_mut() {
            if last.part_type == part_type {
                last.value.push_str(value);
                return;
            }
        }
        self.parts.push(FormatPart {
            part_type,
            value: value.to_owned(),
        });
    }

    fn label(&mut self, text: &str) {
        let rest = text.trim_start_matches(is_literal);
        let label = rest.trim_end_matches(is_literal);
        self.push("literal", &text[..text.len() - rest.len()]);
        self.push(self.current, label);
        self.push("literal", &rest[label.len()..]);
    }
}

impl fmt::Write for NumberParts {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        match self.current {
            // The cached negative currency pattern includes its sign in the affix.
            "currency" => {
                if let Some((at, minus)) = text.match_indices(['-', '−']).next() {
                    self.label(&text[..at]);
                    self.push("minusSign", minus);
                    self.label(&text[at + minus.len()..]);
                } else {
                    self.label(text);
                }
            }
            "compact" | "minusSign" | "percentSign" => self.label(text),
            _ => self.push(self.current, text),
        }
        Ok(())
    }
}

impl PartsWrite for NumberParts {
    type SubPartsWrite = Self;

    fn with_part(
        &mut self,
        part: Part,
        mut write: impl FnMut(&mut Self) -> fmt::Result,
    ) -> fmt::Result {
        let previous = std::mem::replace(&mut self.current, part.value);
        let result = write(self);
        self.current = previous;
        result
    }
}

// Direction marks surround signs and currency symbols in bidirectional text.
fn is_literal(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2066}'..='\u{2069}'
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use icu_decimal::parts;
    use std::fmt::Write;
    use writeable::Writeable;

    #[test]
    fn group_separators_outside_the_digits_are_literals() {
        let mut out = NumberParts::new(&NumberStyle::Decimal);
        out.with_part(parts::INTEGER, |w| {
            w.write_str("1")?;
            w.with_part(parts::GROUP, |w| w.write_str("\u{202f}"))?;
            w.write_str("234")
        })
        .unwrap();
        tagged("compact", "\u{202f}Mio.")
            .write_to_parts(&mut out)
            .unwrap();
        assert_eq!(
            out.parts
                .iter()
                .map(|p| (p.part_type, p.value.as_str()))
                .collect::<Vec<_>>(),
            [
                ("integer", "1"),
                ("group", "\u{202f}"),
                ("integer", "234"),
                ("literal", "\u{202f}"),
                ("compact", "Mio."),
            ]
        );
    }
}
