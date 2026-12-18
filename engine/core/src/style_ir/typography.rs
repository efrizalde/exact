use super::{range, BodyFont, ComputedStyle, StylePropId as P, StyleValue as V};
use crate::CoreFault;

impl Default for BodyFont {
    fn default() -> Self {
        Self::plain(range::Ranged {
            units: 16 * 64,
            precise: 0,
        })
    }
}
impl BodyFont {
    fn plain(size: range::Ranged) -> Self {
        Self {
            size,
            #[cfg(any(test, exact_material_type))]
            material: None,
        }
    }
    /// A positive size in points: `None` at zero and the range's refusal outside it.
    pub fn at(points: f32) -> Result<Option<Self>, CoreFault> {
        let size = range::font_size(f64::from(points))?;
        Ok((points > 0.).then_some(Self::plain(size)))
    }
    /// A positive size inside the range.
    pub fn from_points(points: f32) -> Option<Self> {
        Self::at(points).ok().flatten()
    }
    pub fn points(self) -> f32 {
        range::points(self.size.units, self.size.precise)
    }
}

/// Apply CSS `text-transform` (`0=none, 1=uppercase, 2=lowercase, 3=capitalize`) to `text`
/// (LLP 1064 D5). Zero allocation when `transform == 0`.
pub fn apply_text_transform(text: &str, transform: u8) -> alloc::borrow::Cow<'_, str> {
    use alloc::{borrow::Cow, string::String};
    match transform {
        1 => Cow::Owned(text.to_uppercase()),
        2 => Cow::Owned(text.to_lowercase()),
        3 => {
            let mut out = String::with_capacity(text.len());
            let mut at_word = true;
            for ch in text.chars() {
                if ch.is_alphanumeric() {
                    if at_word {
                        for up in ch.to_uppercase() {
                            out.push(up);
                        }
                        at_word = false;
                    } else {
                        out.push(ch);
                    }
                } else {
                    out.push(ch);
                    at_word = true;
                }
            }
            Cow::Owned(out)
        }
        _ => Cow::Borrowed(text),
    }
}

#[cfg(exact_typography)]
const ANCESTOR_DECORATION: P = P(0x7ffc);

/// Resolved rows for native text measurement and presentation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TypographyRows {
    pub spacing: u32,
    pub clamp: u32,
    pub whitespace: u8,
    pub overflow: u8,
    pub decoration: u8,
    pub overflow_wrap: u8,
    /// `0` = unset (`manual`), otherwise `1 + Hyphens` wire ordinal (`1=none, 2=manual, 3=auto`).
    pub hyphens: u8,
    /// `0` = `auto`, `1` = `balance` (CSS Text 4 `text-wrap-style`).
    pub text_wrap_style: u8,
    /// Two trim bits followed by the edge ordinal fit the spare byte in this row.
    pub text_box: u8,
    /// `0` = `none`, `1` = `uppercase`, `2` = `lowercase`, `3` = `capitalize`.
    pub text_transform: u8,
}

impl TypographyRows {
    pub fn text_box_trim(&self) -> u8 {
        self.text_box & 3
    }

    pub fn text_box_edge(&self) -> u8 {
        self.text_box >> 2
    }
}

impl ComputedStyle {
    pub fn typography(&self) -> TypographyRows {
        let mut rows = self.measurement_typography().unwrap_or_default();
        rows.decoration = self.decoration();
        rows
    }

    /// Terminal-order white-space code (`0=normal, 1=nowrap, 2=pre, 3=pre-wrap, 4=pre-line`).
    pub fn white_space(&self) -> u8 {
        match self.typography().whitespace {
            2 => 1,
            4 => 2,
            1 => 3,
            3 => 4,
            _ => 0,
        }
    }

    pub fn text_overflow(&self) -> u8 {
        self.typography().overflow
    }

    pub fn text_decoration_line(&self) -> u8 {
        self.typography().decoration
    }

    pub fn text_transform(&self) -> u8 {
        match self.extension(P::TEXT_TRANSFORM) {
            Some(V::Keyword(k)) => k as u8,
            _ => 0,
        }
    }

    pub fn opacity(&self) -> f32 {
        f32::from(self.opacity_u8) / 255.0
    }

    pub fn measurement_typography(&self) -> Option<TypographyRows> {
        let start = self
            .tokens
            .partition_point(|(id, _)| *id < (P::LETTER_SPACING.0 | 0x8000));
        let mut rows = TypographyRows::default();
        for &(id, value) in &self.tokens[start..] {
            match (P(id & 0x7fff), value) {
                (P::LETTER_SPACING, Some(V::Factor(n))) => rows.spacing = n,
                (P::LINE_CLAMP, Some(V::Integer(n))) => rows.clamp = n,
                (P::WHITE_SPACE, Some(V::Keyword(n))) => rows.whitespace = n as u8,
                (P::TEXT_OVERFLOW, Some(V::Keyword(n))) => rows.overflow = n as u8,
                (P::OVERFLOW_WRAP, Some(V::Keyword(n))) => rows.overflow_wrap = n as u8,
                (P::HYPHENS, Some(V::Keyword(n))) => rows.hyphens = n as u8 + 1,
                (P::TEXT_WRAP_STYLE, Some(V::Keyword(n))) => rows.text_wrap_style = n as u8,
                (P::TEXT_BOX_TRIM, Some(V::Keyword(n))) => rows.text_box |= n as u8,
                (P::TEXT_BOX_EDGE, Some(V::Keyword(n))) => rows.text_box |= (n as u8) << 2,
                (P::TEXT_TRANSFORM, Some(V::Keyword(n))) => rows.text_transform = n as u8,
                _ => continue,
            }
        }
        (rows != TypographyRows::default()).then_some(rows)
    }

    fn decoration(&self) -> u8 {
        match self.extension(P::TEXT_DECORATION) {
            Some(V::Keyword(lines)) => lines as u8,
            _ => 0,
        }
    }

    #[cfg(exact_typography)]
    pub(crate) fn effective_decoration(&self) -> u8 {
        let ancestor = match self.extension(ANCESTOR_DECORATION) {
            Some(V::Keyword(lines)) => lines as u8,
            _ => 0,
        };
        self.decoration() | ancestor
    }

    pub(super) fn typography_changes(&self, other: &Self) -> bool {
        #[cfg(exact_typography)]
        if self.effective_decoration() != other.effective_decoration() {
            return true;
        }
        [
            P::LETTER_SPACING,
            P::WHITE_SPACE,
            P::OVERFLOW_WRAP,
            P::HYPHENS,
            P::TEXT_WRAP_STYLE,
            P::TEXT_TRANSFORM,
            P::TEXT_BOX_EDGE,
        ]
        .iter()
        .any(|&p| self.extension(p) != other.extension(p))
    }

    pub(super) fn finish_typography(&mut self, parent: Option<&Self>) -> Result<(), CoreFault> {
        let Some(parent) = parent else { return Ok(()) };
        if parent.tokens.is_empty() {
            return Ok(());
        }
        for p in [
            P::LETTER_SPACING,
            P::WHITE_SPACE,
            P::OVERFLOW_WRAP,
            P::HYPHENS,
            P::TEXT_WRAP_STYLE,
            P::TEXT_TRANSFORM,
            P::TEXT_BOX_EDGE,
        ] {
            if let Some(value) = parent.extension(p).filter(|_| self.extension(p).is_none()) {
                self.set_extension(p, value)?;
            }
        }
        #[cfg(exact_typography)]
        {
            let ancestor = parent.effective_decoration() & !self.decoration();
            if ancestor != 0 {
                self.set_extension(ANCESTOR_DECORATION, V::Keyword(ancestor.into()))?;
            }
        }
        Ok(())
    }
}
