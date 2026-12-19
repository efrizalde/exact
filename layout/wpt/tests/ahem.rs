use exact_layout::*;
use std::{collections::BTreeMap, ops::Range, rc::Rc};
use ttf_parser::Face;

pub const DEFAULT_SERIF: FontId = FontId::generic(1, false);

pub fn line_metrics(font: FontId) -> FontMetrics {
    // The font key includes size. For regular 16 px serif, the pinned
    // browser's measureText("x") gives the face metrics. Subtracting
    // ascent and descent from the normal 18 px line gives the gap.
    if font == DEFAULT_SERIF {
        return FontMetrics {
            ascent: 14.,
            descent: 3.,
            line_gap: 1.,
            x_height: 7.15625,
            alphabetic_baseline: 0.,
            ideographic_baseline: -3.,
            hanging_baseline: 11.2,
        };
    }
    DeterministicShaper { em: font.size() }.metrics(font)
}

#[derive(Clone, Copy)]
pub struct GlyphMetric {
    id: u32,
    advance: f32,
}

pub struct Font<'a>(Option<Face<'a>>);
impl<'a> Font<'a> {
    pub fn read(bytes: Option<&'a [u8]>) -> Result<Self, String> {
        let face = bytes
            .map(|bytes| Face::parse(bytes, 0).map_err(|_| "invalid pinned Ahem font"))
            .transpose()?;
        if let Some(face) = &face {
            let em = f32::from(face.units_per_em());
            if f32::from(face.ascender()) / em != 0.8
                || f32::from(-face.descender()) / em != 0.2
                || face.line_gap() != 0
                || face.x_height().map(f32::from) != Some(em * 0.8)
                || face
                    .glyph_index('0')
                    .and_then(|id| face.glyph_hor_advance(id))
                    != Some(face.units_per_em())
            {
                return Err("unexpected metrics in pinned Ahem font".into());
            }
        }
        Ok(Self(face))
    }

    pub fn glyph(&self, ch: char) -> Option<GlyphMetric> {
        if matches!(ch, '\t' | '\n' | '\r' | '\u{000C}' | '\u{2028}') {
            return Some(GlyphMetric { id: 0, advance: 0. });
        }
        if let Some(face) = &self.0 {
            let id = face.glyph_index(ch)?;
            let advance = f32::from(face.glyph_hor_advance(id)?) / f32::from(face.units_per_em());
            return Some(GlyphMetric {
                id: u32::from(id.0),
                advance,
            });
        }
        // Authored seeds run without the external checkout.
        let advance = match ch {
            ' '..='~' | '\u{00A0}' | '\u{00C9}' | '\u{2003}' | '\u{3000}' => 1.,
            '\u{2002}' => 0.5,
            '\u{2004}' => 0.333,
            '\u{2005}' => 0.25,
            '\u{2006}' => 0.167,
            '\u{2009}' => 0.2,
            '\u{200A}' => 0.1,
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' => 0.,
            _ => return None,
        };
        Some(GlyphMetric {
            id: ch.into(),
            advance,
        })
    }
}

#[derive(Clone, Default)]
pub struct Ahem {
    glyphs: Rc<BTreeMap<char, GlyphMetric>>,
}

impl Ahem {
    pub fn new(glyphs: BTreeMap<char, GlyphMetric>) -> Self {
        Self {
            glyphs: Rc::new(glyphs),
        }
    }
}

impl Shaper for Ahem {
    fn shape(&mut self, request: &ShapeRequest<'_>) -> ShapedRun {
        let size = request.font.size();
        let mut glyphs: Vec<_> = request.paragraph[request.target.clone()]
            .char_indices()
            .map(|(offset, ch)| {
                let glyph = if ch == '\u{fffc}' {
                    // The layout engine supplies this position for an atomic inline.
                    GlyphMetric { id: 0, advance: 0. }
                } else {
                    *self.glyphs.get(&ch).unwrap_or_else(|| {
                        panic!("unexpected shaping character U+{:04X}", ch as u32)
                    })
                };
                Glyph {
                    id: glyph.id,
                    advance: glyph.advance * size,
                    x_offset: 0.,
                    y_offset: 0.,
                    cluster: (request.target.start + offset).try_into().unwrap(),
                }
            })
            .collect();
        if request.level.0 & 1 != 0 {
            glyphs.reverse();
        }
        let safe = Some(vec![false; glyphs.len()]);
        ShapedRun {
            font: request.font,
            glyphs: glyphs.into(),
            unsafe_to_break: safe.clone(),
            unsafe_to_concat: safe,
        }
    }

    fn metrics(&mut self, font: FontId) -> FontMetrics {
        line_metrics(font)
    }

    fn fallback(&mut self, text: &str, style: &FontStyle, _: Lang) -> Vec<(Range<usize>, FontId)> {
        if text.is_empty() {
            vec![]
        } else {
            vec![(0..text.len(), style.font)]
        }
    }

    fn word_boundaries(&mut self, _: &str, _: Lang) -> Option<Segmentation> {
        None
    }

    fn capabilities(&self) -> ShaperCapabilities {
        DeterministicShaper::default().capabilities()
    }
}
