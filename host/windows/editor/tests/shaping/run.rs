use exact_layout::{Glyph as LayoutGlyph, ShapeRequest, ShapedRun};
use exact_text::grapheme::GraphemeState;
use windows::Win32::Graphics::DirectWrite::*;
use windows_core::{HRESULT, PCWSTR};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub id: u16,
    pub advance: f32,
    pub offset: DWRITE_GLYPH_OFFSET,
}

#[derive(Debug, PartialEq)]
pub struct Shape {
    pub map: Vec<usize>,
    pub properties: Vec<u16>,
    pub glyphs: Vec<Glyph>,
}

impl Shape {
    // Discard edge context only after both calls agree inside the overlap.
    // A cluster can span several graphemes and a grapheme can span several clusters.
    pub(super) fn join(
        &mut self,
        start: usize,
        next: Shape,
        boundaries: &[bool],
    ) -> Result<(), String> {
        let overlap = self.map.len() - start;
        let shared = |&i: &usize| {
            boundaries[start + i]
                && self.map[start + i - 1] != self.map[start + i]
                && next.map[i - 1] != next.map[i]
        };
        let Some(left) = (overlap / 4..overlap / 2).find(shared) else {
            return Err("no common cluster before join".into());
        };
        let Some(right) = (overlap / 2..3 * overlap / 4).rev().find(shared) else {
            return Err("no common cluster after join".into());
        };
        let a = start + left;
        let b = start + right;
        let old = self.map[a];
        let new = next.map[left];
        if self.glyphs[old..self.map[b]] != next.glyphs[new..next.map[right]]
            || self.properties[a..b] != next.properties[left..right]
            || (left..right).any(|i| self.map[start + i] - old != next.map[i] - new)
        {
            return Err(format!("shaping disagreed across {a}..{b}"));
        }
        self.map.truncate(a);
        self.map
            .extend(next.map[left..].iter().map(|&i| old + (i - new)));
        self.properties.truncate(a);
        self.properties.extend_from_slice(&next.properties[left..]);
        self.glyphs.truncate(old);
        self.glyphs.extend_from_slice(&next.glyphs[new..]);
        Ok(())
    }
}

pub struct Run<'a> {
    pub analyzer: &'a IDWriteTextAnalyzer,
    pub face: &'a IDWriteFontFace,
    pub script: DWRITE_SCRIPT_ANALYSIS,
    pub rtl: bool,
    pub size: f32,
    pub locale: &'a [u16],
}

// The analyzer sees the full context. Its reply contains UTF-16 offsets
// relative to that context, independent of the paragraph and target.
#[derive(Default)]
pub struct Contexts {
    saved: std::collections::HashMap<Box<str>, Entry>,
    pub hits: usize,
}

struct Entry {
    analyzer: IDWriteTextAnalyzer,
    face: IDWriteFontFace,
    script: DWRITE_SCRIPT_ANALYSIS,
    rtl: bool,
    size: f32,
    locale: Box<[u16]>,
    shape: Shape,
}

impl Contexts {
    pub fn request(&mut self, run: &Run<'_>, q: &ShapeRequest<'_>) -> Result<ShapedRun, String> {
        let text = run.context(q)?;
        if text.is_empty() || text.len() > 64 || run.locale.len() > 32 {
            return run.request(q);
        }
        if let Some(old) = self.saved.get(text).filter(|old| {
            old.analyzer == *run.analyzer
                && old.face == *run.face
                && old.script == run.script
                && old.rtl == run.rtl
                && old.size.to_bits() == run.size.to_bits()
                && &*old.locale == run.locale
        }) {
            self.hits += 1;
            return run.project(q, text, &old.shape);
        }
        let shape = run.shape(&text.encode_utf16().collect::<Vec<_>>())?;
        let reply = run.project(q, text, &shape)?;
        if self.saved.len() < 128 && shape.glyphs.len() <= 128 {
            let entry = Entry {
                analyzer: run.analyzer.clone(),
                face: run.face.clone(),
                script: run.script,
                rtl: run.rtl,
                size: run.size,
                locale: run.locale.into(),
                shape,
            };
            self.saved.insert(text.into(), entry);
        }
        Ok(reply)
    }
}

impl Run<'_> {
    pub fn shape(&self, text: &[u16]) -> Result<Shape, String> {
        self.bounded(text, 32000)
    }

    pub fn bounded(&self, text: &[u16], limit: usize) -> Result<Shape, String> {
        const OVERLAP: usize = 512;
        if self.locale.last() != Some(&0) {
            return Err("unterminated locale".into());
        }
        if !(2 * OVERLAP..=32000).contains(&limit) {
            return Err("unsupported shaping limit".into());
        }
        if text.len() <= limit {
            return self.single(text);
        }
        let mut boundaries = vec![false; text.len() + 1];
        let mut state = GraphemeState::default();
        let mut pos = 0;
        for ch in char::decode_utf16(text.iter().copied()) {
            let ch = ch.map_err(|_| "invalid UTF-16")?;
            boundaries[pos] = state.advance(ch);
            pos += ch.len_utf16();
        }
        boundaries[pos] = true;
        let floor = |pos: usize| {
            (pos.saturating_sub(OVERLAP / 2)..=pos)
                .rev()
                .find(|&i| boundaries[i])
                .ok_or("no nearby grapheme boundary")
        };
        let mut end = floor(limit)?;
        let mut output = self.single(&text[..end])?;
        while end < text.len() {
            let start = floor(end - OVERLAP)?;
            let next = floor((start + limit).min(text.len()))?;
            if next <= end {
                return Err("shaping did not advance".into());
            }
            output.join(start, self.single(&text[start..next])?, &boundaries)?;
            end = next;
        }
        Ok(output)
    }

    fn single(&self, text: &[u16]) -> Result<Shape, String> {
        let count = text.len();
        // The cluster indices in one DirectWrite call are u16. Widen them
        // before appending, since the whole run can have more than 65,535 glyphs.
        let mut map = vec![0u16; count];
        let mut properties = vec![DWRITE_SHAPING_TEXT_PROPERTIES::default(); count];
        let mut capacity = (count * 3 / 2 + 16).min(u16::MAX as usize);
        let mut indices = Vec::new();
        let mut glyph_props = Vec::new();
        let mut actual = 0;
        loop {
            indices.resize(capacity, 0u16);
            glyph_props.resize(capacity, DWRITE_SHAPING_GLYPH_PROPERTIES::default());
            let status = unsafe {
                self.analyzer.GetGlyphs(
                    PCWSTR(text.as_ptr()),
                    count as u32,
                    self.face,
                    false,
                    self.rtl,
                    &self.script,
                    PCWSTR(self.locale.as_ptr()),
                    None,
                    None,
                    None,
                    0,
                    capacity as u32,
                    map.as_mut_ptr(),
                    properties.as_mut_ptr(),
                    indices.as_mut_ptr(),
                    glyph_props.as_mut_ptr(),
                    &mut actual,
                )
            };
            match status {
                Ok(()) => break,
                Err(e)
                    if e.code() == HRESULT(0x8007007a_u32 as i32)
                        && capacity < u16::MAX as usize =>
                {
                    capacity = (2 * capacity).min(u16::MAX as usize);
                }
                Err(e) => return Err(format!("GetGlyphs at {count} units: {e}")),
            }
        }
        if map.first().is_some_and(|&v| v != 0)
            || map.last().is_some_and(|&v| u32::from(v) >= actual)
            || !map.is_sorted()
        {
            return Err("invalid logical cluster map".into());
        }
        let mut advances = vec![0.; actual as usize];
        let mut offsets = vec![DWRITE_GLYPH_OFFSET::default(); actual as usize];
        if actual > 0 {
            unsafe {
                self.analyzer
                    .GetGlyphPlacements(
                        PCWSTR(text.as_ptr()),
                        map.as_ptr(),
                        properties.as_mut_ptr(),
                        count as u32,
                        indices.as_ptr(),
                        glyph_props.as_ptr(),
                        actual,
                        self.face,
                        self.size,
                        false,
                        self.rtl,
                        &self.script,
                        PCWSTR(self.locale.as_ptr()),
                        None,
                        None,
                        0,
                        advances.as_mut_ptr(),
                        offsets.as_mut_ptr(),
                    )
                    .map_err(|e| format!("GetGlyphPlacements at {count} units: {e}"))?;
            }
        }
        let glyphs = (0..actual as usize)
            .map(|i| Glyph {
                id: indices[i],
                advance: advances[i],
                offset: offsets[i],
            })
            .collect();
        Ok(Shape {
            map: map.into_iter().map(usize::from).collect(),
            // Compare isShapedAlone and canBreakShapingAfter. Other bits are reserved.
            properties: properties
                .into_iter()
                .map(|p| p._bitfield & 0b101)
                .collect(),
            glyphs,
        })
    }

    // The caller resolves one face, scale, locale and script for the context.
    // Project complete clusters only after shaping both sides of the target.
    pub fn request(&self, q: &ShapeRequest<'_>) -> Result<ShapedRun, String> {
        let text = self.context(q)?;
        if text.is_empty() {
            return Ok(ShapedRun {
                font: q.font,
                glyphs: Box::default(),
                unsafe_to_break: None,
                unsafe_to_concat: None,
            });
        }
        let shape = self.shape(&text.encode_utf16().collect::<Vec<_>>())?;
        self.project(q, text, &shape)
    }

    fn context<'a>(&self, q: &ShapeRequest<'a>) -> Result<&'a str, String> {
        if !q.is_valid() || (q.level.0 & 1 == 1) != self.rtl {
            return Err("invalid DirectWrite request".into());
        }
        Ok(&q.paragraph[q.context.clone()])
    }

    fn project(
        &self,
        q: &ShapeRequest<'_>,
        text: &str,
        shape: &Shape,
    ) -> Result<ShapedRun, String> {
        let mut glyphs = Vec::new();
        let mut unit = 0;
        let mut cluster = q.context.start;
        for (byte, ch) in text.char_indices() {
            let first = shape.map[unit];
            unit += ch.len_utf16();
            if first != shape.map[unit - 1] {
                return Err("cluster splits a surrogate pair".into());
            }
            let end = q.context.start + byte + ch.len_utf8();
            let next = shape.map.get(unit).copied().unwrap_or(shape.glyphs.len());
            if first == next {
                if end == q.target.start || end == q.target.end {
                    return Err("target splits a shaped cluster".into());
                }
                continue;
            }
            if q.target.contains(&cluster) {
                glyphs.extend(shape.glyphs[first..next].iter().map(|g| LayoutGlyph {
                    id: g.id.into(),
                    advance: g.advance,
                    x_offset: g.offset.advanceOffset,
                    y_offset: g.offset.ascenderOffset,
                    cluster: cluster as u32,
                }));
            }
            cluster = end;
        }
        if self.rtl {
            glyphs.reverse();
        }
        Ok(ShapedRun {
            font: q.font,
            glyphs: glyphs.into(),
            unsafe_to_break: None,
            unsafe_to_concat: None,
        })
    }
}

// Only a request for the entire original run can use its cached glyphs.
// Virtual joiners and hyphens can have the same byte count as source text.
pub fn matches_source(
    q: &ShapeRequest<'_>,
    source: &str,
    window: std::ops::Range<usize>,
    run: std::ops::Range<usize>,
) -> bool {
    window.end <= source.len()
        && q.is_valid()
        && q.context == q.target
        && window.len() == q.paragraph.len()
        && window.start + q.target.start == run.start
        && window.start + q.target.end == run.end
        && source.get(run) == Some(&q.paragraph[q.target.clone()])
}
