//! DirectWrite supplies the native wrapping reference until the kernel
//! breaker qualifies on Windows. A hard break bounds shaping context.
use super::{
    line::Navigation,
    prepare::{self, Effect, Effects, Key, Request},
    require, Line, Motion, Reveal, Store,
};
use ropey::{Rope, RopeSlice};
use std::{cell::OnceCell, collections::VecDeque, ops::Range, rc::Rc};
use windows::Win32::{
    Foundation::*,
    Graphics::{Direct2D::ID2D1DCRenderTarget, DirectWrite::*, Gdi::*},
    UI::TextServices::*,
};
use windows_core::{w, Result, BOOL};

mod runs;

fn background(line: RopeSlice<'_>) -> bool {
    let units = line.len_utf16_cu();
    units >= 4096 || super::fallback::defer_layout(units, line.chunks().flat_map(str::encode_utf16))
}

pub(super) use crate::content;

// Keep a snapshot of just this paragraph until DirectWrite needs
// UTF-16. A superseding edit can then skip the conversion entirely.
#[derive(PartialEq)]
enum Text {
    Local(Vec<u16>),
    Deferred(Rope),
}

impl Text {
    fn len(&self) -> usize {
        match self {
            Self::Local(units) => units.len(),
            Self::Deferred(text) => text.len_utf16_cu(),
        }
    }

    // A hint for whether comparing runs can save a color glyph repaint.
    // Only identical DirectWrite runs can keep their pixels.
    fn may_have_pictures(&self) -> bool {
        matches!(self, Self::Local(text) if text.iter().any(|&c| {
            matches!(c, 0xd83c..=0xd83e | 0xfe0f) || super::fallback::bmp_picture(c)
        }))
    }

    fn scalar_start(&self, index: usize) -> usize {
        match self {
            Self::Local(units) => index - usize::from((0xdc00..=0xdfff).contains(&units[index])),
            Self::Deferred(text) => text.char_to_utf16_cu(text.utf16_cu_to_char(index)),
        }
    }
}

// At a soft wrap, the trailing edge of one glyph and the leading edge
// of the next share a UTF-16 offset but sit on different visual lines.
pub(super) struct Hit {
    pub at: usize,
    pub trailing: bool,
}

pub(super) struct Paragraph {
    number: usize,
    start: usize,
    next: usize,
    text: Text,
    effects: Effects,
    pub layout: IDWriteTextLayout,
    // Soft wraps belong to this layout. An earlier edit can move
    // the paragraph or change its line ending without reshaping it.
    wraps: OnceCell<Rc<[u32]>>,
    pub x: f32,
    pub y: f32,
    pub height: f32,
}

impl Paragraph {
    pub(super) fn effects(&self) -> &[Effect] {
        self.effects.as_deref().unwrap_or_default()
    }

    fn wraps(&self, pitch: f32) -> Result<&[u32]> {
        let wraps = if let Some(wraps) = self.wraps.get() {
            wraps
        } else {
            let mut rows =
                vec![DWRITE_LINE_METRICS::default(); (self.height / pitch).ceil() as usize + 1];
            let mut count = 0;
            unsafe {
                self.layout.GetLineMetrics(Some(&mut rows), &mut count)?;
            }
            self.wraps.get_or_init(|| {
                let mut units = 0;
                rows[..count.saturating_sub(1) as usize]
                    .iter()
                    .map(|row| {
                        units += row.length;
                        units
                    })
                    .collect()
            })
        };
        // A final separator can leave an empty DirectWrite row at
        // the document end. It adds no second stop at that offset.
        let end = (self.next - self.start) as u32;
        Ok(wraps.strip_suffix(&[end]).unwrap_or(wraps))
    }

    fn origin(&self) -> (usize, f32, f32) {
        (self.start, self.x, self.y)
    }

    fn end(&self) -> usize {
        self.start + self.text.len()
    }

    fn position(&self, at: usize, trailing: bool) -> Result<(f32, f32, DWRITE_HIT_TEST_METRICS)> {
        let (mut x, mut y) = (0., 0.);
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        let mut index = at.min(self.end()) - self.start;
        let trailing = trailing && index > 0;
        if trailing {
            index = self.text.scalar_start(index - 1);
        }
        unsafe {
            self.layout
                .HitTestTextPosition(index as u32, trailing, &mut x, &mut y, &mut hit)?;
        }
        Ok((x + self.x, y + self.y, hit))
    }

    fn probe(&self, x: f32, y: f32) -> Result<(DWRITE_HIT_TEST_METRICS, bool, bool)> {
        runs::probe(&self.layout, x - self.x, y - self.y)
    }

    fn hit(&self, x: f32, y: f32, flags: u32) -> Result<Hit> {
        let (metrics, trailing, inside) = self.probe(x, y)?;
        if !inside && flags & GXFPF_NEAREST == 0 {
            return Err(TS_E_INVALIDPOINT.into());
        }
        let after = trailing && (flags & GXFPF_ROUND_NEAREST != 0 || !inside);
        let index = metrics.textPosition + if after { metrics.length } else { 0 };
        Ok(Hit {
            at: self.start + index as usize,
            trailing: after,
        })
    }

    fn runs(
        &self,
        at: &Range<usize>,
        view: &Layout,
    ) -> Result<(Vec<DWRITE_HIT_TEST_METRICS>, bool)> {
        let from = at.start.max(self.start);
        let to = at.end.min(self.end());
        if from >= to {
            return Ok((Vec::new(), false));
        }
        let clip = view
            .wrap_width
            .map(|_| ((view.bounds.bottom - view.bounds.top) as f32, view.pitch));
        runs::query(
            &self.layout,
            (from - self.start) as u32..(to - self.start) as u32,
            self.x,
            self.y..self.y + self.height,
            clip,
        )
    }

    // Hit tops sit at the glyph box, half-leading below the row
    // top when an authored pitch centres the face in it. Caret and
    // selection span the pitch row, so snap to its top.
    fn row_top(&self, y: f32, pitch: f32) -> f32 {
        self.y + ((y - self.y) / pitch).round() * pitch
    }

    fn boxes(&self, at: &Range<usize>, view: &Layout, rects: &mut Vec<RECT>) -> Result<bool> {
        let (hits, clipped) = self.runs(at, view)?;
        rects.extend(hits.into_iter().map(|h| {
            let top = if view.wrap_width.is_some() {
                self.row_top(h.top, view.pitch)
            } else {
                h.top
            };
            RECT {
                left: h.left.floor() as i32,
                top: top.floor() as i32,
                right: (h.left + h.width).ceil() as i32,
                bottom: (top + h.height).ceil() as i32,
            }
        }));
        if self.next > self.end() && at.start < self.next && at.end > self.end() {
            let (x, y, hit) = self.position(self.end(), false)?;
            rects.push(RECT {
                left: x as i32,
                top: y as i32,
                right: x as i32 + 3,
                bottom: (y + hit.height) as i32,
            });
        }
        Ok(clipped)
    }
}

pub(super) struct Layout {
    pub revision: u64,
    pub bounds: RECT,
    pub visible: RECT,
    pub paragraphs: VecDeque<Paragraph>,
    pub shaped: usize,
    line_count: usize,
    dpi: u32,
    wrap_width: Option<f32>,
    selection: Range<usize>,
    active_end: usize,
    trailing: bool,
    pitch: f32,
    target: ID2D1DCRenderTarget,
}

struct Builder<'a> {
    source: Rope,
    #[cfg(feature = "markdown")]
    markdown: Option<crate::Markdown>,
    cache: [Option<&'a Layout>; 3],
    renderer: &'a Line,
    format: IDWriteTextFormat,
    spacing: f32,
    width: f32,
    key: Key,
    navigation: Navigation,
    queued_span: Option<usize>,
    shaped: usize,
}

impl Builder<'_> {
    fn cached(
        &self,
        number: usize,
        deferred: bool,
        accepts: impl Fn(&Paragraph, bool) -> bool,
    ) -> Option<&Paragraph> {
        let mut views = self.cache.into_iter().flatten();
        let from_end = self.source.len_lines() - number;
        let found = views.clone().find_map(|l| {
            // A splice leaves the prefix at its old index and the suffix
            // at its old distance from the end, even across hard breaks.
            let find = |index: usize| {
                l.paragraphs
                    .get(index.checked_sub(l.paragraphs[0].number)?)
                    .filter(|p| accepts(p, l.revision == self.key.revision && index == number))
            };
            find(number).or_else(|| {
                l.line_count
                    .checked_sub(from_end)
                    .filter(|&suffix| suffix != number)
                    .and_then(find)
            })
        });
        if found.is_some() || !deferred {
            return found;
        }
        // A moved paragraph or a copy can miss both positions. Only
        // the full text can establish a match at a different index.
        views.find_map(|l| {
            l.paragraphs.iter().find(|p| {
                p.number != number && l.line_count - p.number != from_end && accepts(p, false)
            })
        })
    }

    // A cold paragraph outside the clip must not hold up visible text.
    // Keep warm neighbors for scrolling. A navigation retry needs the
    // actual offscreen geometry even if that means measuring it now.
    fn margin(&self, number: usize, above: bool) -> bool {
        use Motion::*;
        let needed = match self.navigation {
            Navigation::Immediate(_) => true,
            Navigation::Queued(Up | Left | PageUp) => above,
            Navigation::Queued(Down | Right | PageDown) => !above,
            _ => false,
        };
        if needed || self.renderer.prepare.is_none() {
            return true;
        }
        let line = content(self.source.line(number));
        !background(line)
            || self
                .cached(number, true, |p, unchanged| {
                    unchanged || matches!(&p.text, Text::Deferred(saved) if saved.slice(..) == line)
                })
                .is_some()
    }

    fn paragraph(&mut self, number: usize) -> Result<Paragraph> {
        let first = self.source.line_to_char(number);
        let start = self.source.char_to_utf16_cu(first);
        let whole = self.source.line(number);
        let next = start + whole.len_utf16_cu();
        let line = content(whole);
        let text = if self.renderer.prepare.is_some() && background(line) {
            Text::Deferred(line.into())
        } else {
            Text::Local(line.chunks().flat_map(str::encode_utf16).collect())
        };
        let decorate = || match &text {
            Text::Local(units) => (self.renderer.decorate)(number, units),
            Text::Deferred(_) => Vec::new(),
        };
        #[cfg(feature = "markdown")]
        let decorations = self
            .markdown
            .as_mut()
            .map_or_else(decorate, |m| m.line(number));
        #[cfg(not(feature = "markdown"))]
        let decorations = decorate();
        let cached = self.cached(number, matches!(text, Text::Deferred(_)), |p, unchanged| {
            (unchanged || p.text == text)
                && p.effects().iter().map(|(span, _)| span).eq(&decorations)
        });
        let wraps = cached.map(|p| p.wraps.clone()).unwrap_or_default();
        let (layout, height, effects) = if let Some(p) = cached {
            (p.layout.clone(), p.height, p.effects.clone())
        } else {
            self.shaped += 1;
            let mut brushes = Vec::with_capacity(decorations.len());
            for span in decorations {
                let brush = self.renderer.brush(span.rgba)?;
                brushes.push((span, brush));
            }
            let effects = (!brushes.is_empty()).then(|| brushes.into());
            let factory = &self.renderer.factory;
            let prepare = self.renderer.prepare.as_ref();
            match &text {
                Text::Deferred(source) => {
                    let request = Request {
                        key: self.key,
                        number,
                        text: source.clone(),
                        format: self.format.clone(),
                        spacing: self.spacing,
                        effects,
                    };
                    prepare
                        .ok_or(E_UNEXPECTED)?
                        .paragraph(request, factory, self.queued_span)?
                }
                Text::Local(units) => prepare::layout(
                    factory,
                    &self.format,
                    self.width,
                    units,
                    effects,
                    prepare.is_some(),
                    None,
                    self.spacing,
                )?,
            }
        };
        Ok(Paragraph {
            wraps,
            number,
            start,
            next,
            text,
            effects,
            layout,
            x: 0.,
            y: 0.,
            height,
        })
    }

    fn prepend(&mut self, rows: &mut VecDeque<Paragraph>, margin: f32) -> Result<()> {
        while rows[0].number > 0 && rows[0].y > -margin {
            let number = rows[0].number - 1;
            if rows[0].y <= 0. && !self.margin(number, true) {
                break;
            }
            let mut row = self.paragraph(number)?;
            row.y = rows[0].y - row.height;
            rows.push_front(row);
        }
        Ok(())
    }
}

impl Layout {
    fn width(&self) -> f32 {
        (self.bounds.right - self.bounds.left) as f32
    }

    pub fn build(
        renderer: &Line,
        store: &Store,
        (bounds, visible): (RECT, RECT),
        dpi: u32,
        (turns, scroll): (&super::wheel::Wheel, i32),
        caret_width: i32,
        navigation: Navigation,
    ) -> Result<Self> {
        let doc = store.document.borrow();
        let (source, selection, revision) = (doc.text.clone(), doc.selection(), doc.revision());
        #[cfg(feature = "markdown")]
        let markdown = doc.markdown();
        drop(doc);
        let active_end = store.active_end(&selection);
        // Reflow can retire every layout while the reader is several
        // screens away from the caret. Keys still need the caret's rows.
        let requested = store.reveal.get();
        let follow = matches!(
            navigation,
            Navigation::Paint
                | Navigation::Immediate(
                    Motion::ScreenPoint(_) | Motion::WordAt(_) | Motion::ExtendWord(..)
                )
        );
        let reveal = match requested {
            Reveal::Reading {
                revision: saved,
                at,
            } if follow && saved == revision => Reveal::Text(at, true),
            other => other,
        };
        let caret = match reveal {
            Reveal::Text(at, _) => at,
            _ => active_end,
        };
        let trailing = store.trailing.get();
        let width = (bounds.right - bounds.left) as f32;
        let height = (bounds.bottom - bounds.top) as f32;
        let display = dpi as f32 / 96.;
        let scale = display * store.text_scale.get();
        let last = source.len_lines() - 1;
        require(store.multiline || last == 0)?;
        // The authored face where the plan gave one, else the plain
        // editor's Segoe UI 16px on a 22px pitch. An authored pitch
        // centres the face's natural line box in it (half-leading);
        // without one the natural pitch stands.
        let font = store.font();
        let (format, pitch, spacing) = unsafe {
            let (format, pitch, baseline, spacing) = match &font {
                Some(font) => {
                    let format = font.format(&renderer.factory, scale)?;
                    let probe = renderer.factory.CreateTextLayout(
                        &[0x41, 0x67],
                        &format,
                        f32::MAX,
                        f32::MAX,
                    )?;
                    let mut lines = [DWRITE_LINE_METRICS::default()];
                    let mut count = 1;
                    probe.GetLineMetrics(Some(&mut lines), &mut count)?;
                    let natural = lines[0];
                    let pitch = font
                        .line_height
                        .map_or(natural.height, |height| (height * scale).round());
                    let baseline = (natural.baseline + (pitch - natural.height) / 2.).max(0.);
                    (format, pitch, baseline, font.spacing * scale)
                }
                None => {
                    let format = renderer.factory.CreateTextFormat(
                        w!("Segoe UI"),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        16. * scale,
                        w!(""),
                    )?;
                    (format, (22. * scale).round(), (17. * scale).round(), 0.)
                }
            };
            if store.multiline || font.is_some() {
                format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, pitch, baseline)?;
            }
            format.SetWordWrapping(if store.multiline {
                DWRITE_WORD_WRAPPING_EMERGENCY_BREAK
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
            (format, pitch, spacing)
        };
        // Apply the shared line fit allowance before scaling. Rounding the
        // two window edges can otherwise move a word to another line.
        let wrap_width = store.multiline.then(|| {
            store.wrap_dips.get().map_or(width, |dips| {
                (dips as f32 + exact_layout_unit::FIT_ALLOWANCE as f32) * display
            })
        });
        // A leading-aligned, unwrapped line scrolls inside the viewport.
        // A resize changes its origin and clip but keeps its glyph positions.
        let compatible =
            |l: &&Layout| l.dpi == dpi && l.wrap_width == wrap_width && l.target == renderer.target;
        let old = store.layout.borrow().clone();
        let old = old.as_deref().filter(compatible);
        let saved = store
            .history
            .borrow()
            .as_ref()
            .map_or([None, None], |h| h.saved.clone());
        let [recent, older] = saved.each_ref().map(|l| l.as_deref().filter(compatible));
        let scrolling = store.multiline
            && follow
            && matches!(requested, Reveal::Pinned | Reveal::Reading { .. });
        let pinned = old
            .filter(|l| {
                scrolling
                    && l.revision == revision
                    && l.selection == selection
                    && l.trailing == trailing
                    && (matches!(requested, Reveal::Reading { .. })
                        || bounds.bottom - bounds.top >= l.bounds.bottom - l.bounds.top)
            })
            .and_then(|l| l.paragraphs.iter().find(|p| p.y + p.height > 0.));
        let number = match pinned {
            Some(top) => top.number,
            None => source.char_to_line(source.utf16_cu_to_char(caret)),
        };
        let mut builder = Builder {
            source,
            #[cfg(feature = "markdown")]
            markdown,
            cache: [old, recent, older],
            renderer,
            format,
            spacing,
            width: wrap_width.unwrap_or(width),
            navigation,
            queued_span: match navigation {
                Navigation::Immediate(_) => None,
                // Only another turn needs space in the pending list.
                Navigation::Paint if scroll != 0 && turns.full() => None,
                // Each hard paragraph occupies at least one row. Allow one
                // extra row on either side of the field for movement.
                Navigation::Paint if matches!(reveal, Reveal::Caret) => {
                    Some(((height / pitch).ceil() + 2.) as usize)
                }
                _ => Some(usize::MAX),
            },
            key: Key {
                revision,
                font_epoch: store.font_epoch.get(),
                dpi,
                wrap_width,
            },
            shaped: 0,
        };
        let mut focus = builder.paragraph(number)?;
        if let Some(top) = pinned {
            focus.y = top.y;
        } else {
            let anchor = matches!(reveal, Reveal::Text(..));
            let (x, y, _) = focus.position(caret, !anchor && trailing)?;
            if store.multiline {
                // Font ascenders can put the hit box fractionally above the line.
                let y = (y / pitch).round() * pitch;
                let max = (height - pitch).max(0.);
                let prior = old.and_then(|l| l.paragraphs.iter().find(|p| p.number == number));
                let top = match reveal {
                    Reveal::Page(row) => row - y,
                    Reveal::Text(_, true) => -y,
                    Reveal::Text(_, false) => max - y,
                    // A skipped paragraph above the view enters at the top,
                    // just as it would with a measured row in the margin.
                    _ if old.is_some_and(|l| l.paragraphs[0].number == number + 1) => -y,
                    _ => prior.map_or(if number == 0 { 0. } else { max }, |p| p.y),
                };
                focus.y = top.clamp(-y, max - y);
            } else {
                let right = (width - caret_width as f32 - 1.).max(0.);
                let prior = match reveal {
                    Reveal::Left(left) => left,
                    _ => old.map_or(0., |l| l.paragraphs[0].x),
                };
                // On long lines GetMetrics can miss the last visible edge
                // by hundreds of pixels. Scroll in the caret's coordinates.
                let (edge, _, _) = focus.probe(f32::MAX, focus.height / 2.)?;
                let extent = if edge.bidiLevel == 0 {
                    focus.position(focus.end(), false)?.0
                } else {
                    edge.left + edge.width
                };
                let limit = (right - extent).min(0.);
                focus.x = match reveal {
                    Reveal::Text(_, true) => (-x).clamp(limit, 0.),
                    Reveal::Text(_, false) => (right - x).clamp(limit, 0.),
                    _ => prior.max(limit).max(-x).min(right - x),
                };
            }
        }
        let distance = |lines: i32| (lines as f32 * pitch).clamp(-height, height);
        if scrolling && turns.is_empty() {
            focus.y -= distance(scroll);
        }
        let mut view = Self {
            revision,
            bounds,
            visible,
            wrap_width,
            paragraphs: VecDeque::from([focus]),
            shaped: 0,
            line_count: last + 1,
            dpi,
            selection,
            active_end,
            trailing,
            pitch,
            target: renderer.target.clone(),
        };
        if let Err(e) = view.fill(&mut builder) {
            // A missing neighbor can shift every row on screen. Only
            // relative keyboard moves can use the rows already shaped.
            if e.code() == TS_E_NOLAYOUT {
                store.ready_rows.replace(Some(view.into()));
            }
            return Err(e);
        }
        if scrolling && !turns.is_empty() {
            // Resolve the new page before replay. A turn clipped at the
            // document edge must not cancel a later turn back into it.
            for turn in turns.steps().chain((scroll != 0).then_some(scroll)) {
                let shift = distance(turn);
                for row in &mut view.paragraphs {
                    row.y -= shift;
                }
                view.fill(&mut builder)?;
                view.paragraphs
                    .retain(|row| row.y + row.height > -pitch && row.y < height + pitch);
            }
        }
        view.shaped = builder.shaped;
        Ok(view)
    }

    fn fill(&mut self, builder: &mut Builder<'_>) -> Result<()> {
        let height = (self.bounds.bottom - self.bounds.top) as f32;
        let pitch = self.pitch;
        let rows = &mut self.paragraphs;
        // Only a page key that ran out of cached rows needs a second
        // screen of geometry. Ordinary edits can omit a cold neighbor.
        use Navigation::{Immediate, Queued};
        let (above, below) = match builder.navigation {
            Immediate(Motion::PageUp) | Queued(Motion::PageUp) => (height.max(pitch), pitch),
            Immediate(Motion::PageDown) | Queued(Motion::PageDown) => (pitch, height.max(pitch)),
            _ => (pitch, pitch),
        };
        builder.prepend(rows, above)?;
        if rows[0].y > 0. {
            let shift = rows[0].y;
            for p in rows.iter_mut() {
                p.y -= shift;
            }
        }
        while let Some(p) = rows.back() {
            let bottom = p.y + p.height;
            if p.number + 1 == self.line_count || bottom >= height + below {
                break;
            }
            if bottom >= height && !builder.margin(p.number + 1, false) {
                break;
            }
            let mut next = builder.paragraph(p.number + 1)?;
            next.y = bottom;
            rows.push_back(next);
        }
        let end = rows.back().unwrap();
        let gap = height - end.y - end.height;
        if builder.key.wrap_width.is_some() && gap > 0. {
            for p in rows.iter_mut() {
                p.y += gap;
            }
            builder.prepend(rows, above)?;
            let shift = rows[0].y.max(0.);
            for p in rows {
                p.y -= shift;
            }
        }
        Ok(())
    }

    fn paragraph(&self, at: usize) -> Result<&Paragraph> {
        self.paragraphs
            .iter()
            .find(|p| (p.start..=p.end()).contains(&at))
            .ok_or_else(|| TS_E_NOLAYOUT.into())
    }

    fn row(&self, y: f32) -> &Paragraph {
        self.paragraphs
            .iter()
            .find(|p| y < p.y + p.height)
            .unwrap_or_else(|| self.paragraphs.back().unwrap())
    }

    fn movement_row(&self, y: f32) -> Result<&Paragraph> {
        let row = self.row(y);
        if (y < row.y && row.number > 0)
            || (y >= row.y + row.height && row.number + 1 < self.line_count)
        {
            return Err(TS_E_NOLAYOUT.into());
        }
        Ok(row)
    }

    pub fn caret(&self, point: usize) -> Result<Option<(f32, f32, f32)>> {
        let Ok(p) = self.paragraph(point) else {
            return Ok(None);
        };
        let (x, y, _hit) = p.position(point, self.trailing)?;
        let y = p.row_top(y, self.pitch);
        let bottom = (self.bounds.bottom - self.bounds.top) as f32;
        // The hit height is the face's natural line box; the caret
        // spans the pitch row it stands in.
        Ok((y + self.pitch > 0. && y < bottom).then_some((x, y, self.pitch)))
    }

    // Remember one text position across the entire resize. Sampling
    // the start of each new row would drift backward on every rewrap.
    pub(super) fn pin(&self, previous: Reveal, scrolled: bool) -> Result<Reveal> {
        if !scrolled && !matches!(previous, Reveal::Text(..)) {
            return Ok(match previous {
                Reveal::Reading { revision, .. } if revision == self.revision => previous,
                _ => Reveal::Pinned,
            });
        }
        if self.wrap_width.is_none() || self.caret(self.active_end)?.is_some() {
            return Ok(Reveal::Pinned);
        }
        let top = self.row(0.);
        let (cluster, _, _) = top.probe(0., 0.)?;
        Ok(Reveal::Reading {
            revision: self.revision,
            at: top.start + cluster.textPosition as usize,
        })
    }

    pub fn hit(&self, point: POINT, flags: u32) -> Result<Hit> {
        let r = self.bounds;
        let inside = (r.left..r.right).contains(&point.x)
            && (self.visible.top..self.visible.bottom).contains(&point.y);
        if !inside && flags & GXFPF_NEAREST == 0 {
            return Err(TS_E_INVALIDPOINT.into());
        }
        let y = point.y.saturating_sub(r.top) as f32;
        // A partial row can fill only part of the one-row margin.
        // Check as far as the pointer reaches within that margin.
        if !inside {
            self.movement_row(y.clamp(-self.pitch, (r.bottom - r.top - 1) as f32 + self.pitch))?;
        }
        self.row(y)
            .hit(point.x.saturating_sub(r.left) as f32, y, flags)
    }

    // A missing adjacent row belongs to a different paragraph. Its
    // outer edge must have the same logical and visual position.
    fn across_break(&self, store: &Store, row: &Paragraph, start: bool) -> Result<Hit> {
        if store.is_composing() {
            return Err(TS_E_NOLAYOUT.into());
        }
        let doc = store.document.borrow();
        let at = if start {
            row.next
        } else {
            let width = self.width();
            if width < self.pitch || self.wrap_width.is_none_or(|w| w > width + 1.) {
                return Err(TS_E_NOLAYOUT.into());
            }
            doc.adjacent(row.start, false).map_err(super::position)?
        };
        if inward(&doc, at, start, true).is_none() || !store.direction_known(&doc, at, false) {
            return Err(TS_E_NOLAYOUT.into());
        }
        Ok(Hit {
            at,
            trailing: !start,
        })
    }

    // At a direction boundary two logical offsets can share one x.
    // Probe inside the next glyph to choose the run the key enters.
    fn horizontal(&self, store: &Store, at: usize, right: bool, anchor: &mut usize) -> Result<Hit> {
        let row = self.paragraph(at)?;
        let trailing = store.trailing.get();
        let (x, y, caret) = row.position(at, trailing)?;
        let center = y + caret.height / 2.;
        let local = x - row.x;
        let step = local.next_up() - local;
        let delta = step.max(0.25);
        let (mut m, _, mut inside) = row.probe(x + if right { delta } else { -delta }, center)?;
        // Far along a line, rounding can erase a quarter pixel. Even
        // the next representable coordinate can skip a narrow space.
        if step >= 0.25 && !store.multiline {
            let ahead = right == (caret.bidiLevel % 2 == 0);
            let (edge, _, near) = row.position(at, !ahead)?;
            if near.width > 0. && near.bidiLevel == caret.bidiLevel && (x - edge).abs() <= step {
                (m, inside) = (near, true);
            } else {
                // At a direction change, check the visual edge itself.
                let (h, _, on_line) = row.probe(x, center)?;
                let edge = if right { h.left } else { h.left + h.width };
                if on_line && h.width > 0. && edge == local {
                    (m, inside) = (h, true);
                }
            }
        }
        if !inside {
            let next_y = center + if right { self.pitch } else { -self.pitch };
            let Ok(next) = self.movement_row(next_y) else {
                return self.across_break(store, row, right);
            };
            if !store.multiline || next_y < next.y || next_y >= next.y + next.height {
                return Ok(Hit { at, trailing });
            }
            let edge = if right { 0. } else { self.width() };
            let mut hit = next.hit(edge, next_y, GXFPF_NEAREST | GXFPF_ROUND_NEAREST)?;
            // Finish crossing a grapheme split across two visual rows.
            let boundary = store.document.borrow().grapheme_edge(hit.at, right);
            if boundary != hit.at {
                hit.at = boundary;
                hit.trailing = right;
            }
            return Ok(hit);
        }
        let forward = right == (m.bidiLevel % 2 == 0);
        let start = row.start + m.textPosition as usize;
        let end = start + m.length as usize;
        let edge = if forward { start } else { end };
        let from = if start < at && at < end { at } else { edge };
        let doc = store.document.borrow();
        let next = doc.adjacent(from, forward).map_err(super::position)?;
        if *anchor == at && from != at {
            *anchor = doc.adjacent(next, !forward).map_err(super::position)?;
        }
        Ok(Hit {
            at: next,
            trailing: forward,
        })
    }

    pub fn vertical(
        &self,
        at: usize,
        trailing: bool,
        motion: Motion,
        store: &Store,
        reveal: &mut Reveal,
    ) -> Result<Hit> {
        let row = self.paragraph(at)?;
        let (x, y, _) = row.position(at, trailing)?;
        let target = store.column.get().unwrap_or(x);
        let step = if matches!(motion, Motion::PageUp | Motion::PageDown) {
            let height = (self.bounds.bottom - self.bounds.top) as f32;
            let top = y.round();
            if top + self.pitch <= 0. || top >= height {
                return Err(TS_E_NOLAYOUT.into());
            }
            *reveal = Reveal::Page(top);
            ((height / self.pitch).floor() - 1.).max(1.)
        } else {
            1.
        };
        let down = matches!(motion, Motion::Down | Motion::PageDown);
        let next_y = y + (0.5 + if down { step } else { -step }) * self.pitch;
        let hit = match self.movement_row(next_y) {
            Err(_) if matches!(motion, Motion::Down) && target == 0. => {
                self.across_break(store, row, true)?
            }
            Err(e) => return Err(e),
            Ok(next) if next_y < next.y => Hit {
                at: next.start,
                trailing: false,
            },
            Ok(next) if next_y >= next.y + next.height => Hit {
                at: next.end(),
                trailing: false,
            },
            Ok(next) => next.hit(target, next_y, GXFPF_NEAREST | GXFPF_ROUND_NEAREST)?,
        };
        store.column.set(Some(target));
        Ok(hit)
    }

    pub fn edge(&self, at: usize, trailing: bool, end: bool) -> Result<Hit> {
        let row = self.paragraph(at)?;
        let (_, y, _) = row.position(at, trailing)?;
        let x = if end { self.width() } else { 0. };
        row.hit(x, y + self.pitch / 2., GXFPF_NEAREST | GXFPF_ROUND_NEAREST)
    }

    pub fn boxes(&self, at: Range<usize>) -> Result<Vec<RECT>> {
        self.range_boxes(at).map(|(rects, _)| rects)
    }

    fn range_boxes(&self, at: Range<usize>) -> Result<(Vec<RECT>, bool)> {
        let mut boxes = Vec::new();
        let mut clipped =
            at.start < self.paragraphs[0].start || at.end > self.paragraphs.back().unwrap().next;
        if !at.is_empty() {
            for row in &self.paragraphs {
                clipped |= row.boxes(&at, self, &mut boxes)?;
            }
        }
        Ok((boxes, clipped))
    }

    pub(super) fn paragraph_range(&self) -> Range<usize> {
        let start = self.paragraphs[0].number;
        start..start + self.paragraphs.len()
    }

    pub(super) fn line_steps(
        &self,
        number: usize,
        at: usize,
        forward: bool,
        limit: usize,
    ) -> Result<Option<(usize, usize)>> {
        let Some(p) = number
            .checked_sub(self.paragraphs[0].number)
            .and_then(|i| self.paragraphs.get(i))
        else {
            return Ok(None);
        };
        let wraps = p.wraps(self.pitch)?;
        // At a shared edge the direction picks the row to enter.
        let index = wraps.partition_point(|&offset| {
            let end = p.start + offset as usize;
            end < at || (forward && end == at)
        });
        if forward {
            let steps = limit.min(wraps.len() + 1 - index);
            let end = wraps
                .get(index + steps - 1)
                .map_or(p.next, |&n| p.start + n as usize);
            Ok(Some((end, steps)))
        } else {
            let steps = limit.min(index + 1);
            let start = index
                .checked_sub(steps)
                .map_or(p.start, |i| p.start + wraps[i] as usize);
            Ok(Some((start, steps)))
        }
    }

    pub(super) fn visible_spans(&self) -> Result<Vec<Range<usize>>> {
        let w = self.width();
        if self.visible == RECT::default() {
            return Ok(std::iter::once(self.active_end..self.active_end).collect());
        }
        let top = (self.visible.top - self.bounds.top) as f32;
        let bottom = (self.visible.bottom - self.bounds.top) as f32;
        let mut spans = Vec::new();
        for p in &self.paragraphs {
            if p.y >= bottom || p.y + p.height <= top {
                continue;
            }
            for run in p.runs(&(p.start..p.end()), self)?.0 {
                if run.top >= bottom
                    || run.top + run.height <= top
                    || run.left >= w
                    || run.left + run.width <= 0.
                {
                    continue;
                }
                let mut start = run.textPosition;
                let mut end = start + run.length;
                // A horizontally scrolled run can cross either clip edge.
                for (x, clipped) in [(0., run.left < 0.), (w, run.left + run.width > w)] {
                    if clipped {
                        let (edge, _, _) = p.probe(x, run.top + run.height / 2.)?;
                        if (x == 0.) == (run.bidiLevel % 2 == 0) {
                            start = start.max(edge.textPosition);
                        } else {
                            end = end.min(edge.textPosition + edge.length);
                        }
                    }
                }
                if start < end {
                    spans.push(p.start + start as usize..p.start + end as usize);
                }
            }
            if p.next > p.end() && p.y + p.height - self.pitch < bottom && p.y + p.height > top {
                spans.push(p.end()..p.next);
            }
        }
        spans.sort_unstable_by_key(|r| r.start);
        let mut joined = Vec::<Range<usize>>::new();
        for span in spans {
            if let Some(prev) = joined.last_mut().filter(|r| r.end >= span.start) {
                prev.end = prev.end.max(span.end);
            } else {
                joined.push(span);
            }
        }
        if joined.is_empty() {
            let at = self.row(top).start;
            joined.push(at..at);
        }
        Ok(joined)
    }

    pub(super) fn row_top(&self, y: f32) -> f32 {
        let origin = self.paragraphs[0].y;
        origin + ((y - origin) / self.pitch).round() * self.pitch
    }

    pub(super) fn span_rects(&self, at: Range<usize>) -> Result<Vec<RECT>> {
        let mut rows = Vec::<RECT>::new();
        let mut boxes = self.boxes(at)?;
        // DirectWrite can place a newline a fraction above its text.
        // Use the uniform line pitch before clipping partial rows.
        if self.wrap_width.is_some() {
            for rect in &mut boxes {
                rect.top = self.row_top(rect.top as f32).round() as i32;
                rect.bottom = rect.top + self.pitch as i32;
            }
        }
        boxes.sort_unstable_by_key(|r| (r.top, r.left));
        for mut rect in boxes {
            let mut visible = RECT::default();
            unsafe {
                OffsetRect(&mut rect, self.bounds.left, self.bounds.top).ok()?;
                if !IntersectRect(&mut visible, &rect, &self.visible).as_bool() {
                    continue;
                }
            }
            if let Some(row) = rows
                .last_mut()
                .filter(|r| r.top == visible.top && r.bottom == visible.bottom)
            {
                row.right = row.right.max(visible.right);
            } else {
                rows.push(visible);
            }
        }
        Ok(rows)
    }

    pub fn extent(&self, at: Range<usize>) -> Result<(RECT, BOOL)> {
        let mut rect = RECT::default();
        let (boxes, mut clipped) = self.range_boxes(at)?;
        for mut ink in boxes {
            let mut visible = RECT::default();
            let previous = rect;
            unsafe {
                OffsetRect(&mut ink, self.bounds.left, self.bounds.top).ok()?;
                let _ = IntersectRect(&mut visible, &ink, &self.visible);
                let _ = UnionRect(&mut rect, &previous, &visible);
            }
            clipped |= ink != visible;
        }
        Ok((rect, clipped.into()))
    }

    // Navigation can borrow free history slots for long paragraphs.
    // Keep the original size during a resize drag.
    pub fn can_save(&self, next: &Self, saved: Option<&Self>) -> bool {
        let same_size = |a: &Self, b: &Self| a.dpi == b.dpi && a.wrap_width == b.wrap_width;
        let moving = self.revision == next.revision;
        if moving {
            let available = saved.is_none_or(|l| {
                l.revision == self.revision
                    && l.target == self.target
                    && (same_size(next, l) || same_size(self, l))
            });
            if self.target != next.target || !available {
                return false;
            }
        }
        let retained = next.paragraphs[0].number..=next.paragraphs.back().unwrap().number;
        let still_visible = |p: &Paragraph| {
            moving
                && same_size(self, next)
                && (retained.contains(&p.number)
                    || next.paragraphs.iter().any(|q| q.layout == p.layout))
        };
        self.fits_with(None)
            && self.paragraphs.iter().any(|p| {
                (matches!(p.text, Text::Deferred(_)) && !still_visible(p))
                    || (!moving
                        && self.paragraphs.len() == 1
                        && self.wrap_width.is_some()
                        && p.height > (self.bounds.bottom - self.bounds.top) as f32
                        && p.text.may_have_pictures())
            })
    }

    pub fn fits_with(&self, other: Option<&Self>) -> bool {
        let count = self.paragraphs.len() + other.map_or(0, |l| l.paragraphs.len());
        let units = |l: &Self| l.paragraphs.iter().map(|p| p.text.len()).sum::<usize>();
        count <= 64 && units(self) + other.map_or(0, units) <= super::prepare::SAVED_UNITS
    }

    // The bitmap can scroll only when one tall paragraph owns the view.
    // Otherwise exactly one layout can change and every origin must stay put.
    pub fn repaint_pair<'a>(
        &'a self,
        old: &'a Self,
        colored: bool,
    ) -> Option<(&'a Paragraph, &'a Paragraph)> {
        let scrolling = self.revision == old.revision;
        if (scrolling && (!colored || self.paragraphs.len() != 1))
            || self.bounds != old.bounds
            || self.dpi != old.dpi
            || self.wrap_width != old.wrap_width
            || self.target != old.target
            || self.paragraphs.len() != old.paragraphs.len()
        {
            return None;
        }
        if self.paragraphs.len() > 1 {
            let mut pair = None;
            for (a, b) in old.paragraphs.iter().zip(&self.paragraphs) {
                if a.x != b.x || a.y != b.y {
                    return None;
                }
                if a.layout != b.layout {
                    if pair.is_some() || a.y <= 0. {
                        return None;
                    }
                    pair = Some((a, b));
                }
            }
            return pair;
        }
        let (a, b) = (&old.paragraphs[0], &self.paragraphs[0]);
        let tall = self.wrap_width.is_some()
            && a.height.min(b.height) > (self.bounds.bottom - self.bounds.top) as f32;
        if scrolling {
            return (tall && a.x == b.x && a.layout == b.layout).then_some((a, b));
        }
        let fixed = || a.y == b.y && a.text.may_have_pictures() && b.text.may_have_pictures();
        (colored && a.x == b.x && (tall || fixed())).then_some((a, b))
    }

    // Layout identity includes text and all drawing effects. A splice
    // can retain a layout but move its selection or its screen origin.
    pub fn same_ink(&self, old: &Self) -> bool {
        self.bounds.right - self.bounds.left == old.bounds.right - old.bounds.left
            && self.bounds.bottom - self.bounds.top == old.bounds.bottom - old.bounds.top
            && self.dpi == old.dpi
            && self.paragraphs.len() == old.paragraphs.len()
            && self
                .paragraphs
                .iter()
                .zip(&old.paragraphs)
                .all(|(a, b)| a.layout == b.layout && a.origin() == b.origin())
    }

    pub fn changed(&self, old: &Self) -> bool {
        self.revision != old.revision
            || self.bounds != old.bounds
            || self.visible != old.visible
            || self.dpi != old.dpi
            || self.wrap_width != old.wrap_width
            || self.paragraphs[0].origin() != old.paragraphs[0].origin()
    }
}

// At a hard edge the inward grapheme is known before the rows are.
// The position between CR and LF is inside a single break.
fn inward(doc: &crate::Document, at: usize, forward: bool, crossing: bool) -> Option<usize> {
    let text = &doc.text;
    let i = text.utf16_cu_to_char(at);
    let previous = || i.checked_sub(1).map(|p| text.char(p));
    let boundary = if forward {
        i == 0 || previous() == Some('\n')
    } else {
        match text.get_char(i) {
            None => true,
            Some('\n') => previous() != Some('\r'),
            Some('\r') => text.get_char(i + 1) == Some('\n'),
            _ => false,
        }
    };
    if !boundary {
        return None;
    }
    let next = doc.adjacent(at, forward).ok()?;
    let units = next.abs_diff(at);
    let chars = text.chars_at(i);
    let outward = if forward { chars } else { chars.reversed() };
    if units != 0 && super::edge::rtl(outward, units, true) == Some(false) {
        return Some(next);
    }
    // Crossing from a neighboring row also needs a hit at the viewport
    // edge. A wide glyph or trailing space can be clipped.
    if crossing || !(1..=64).contains(&units) {
        return None;
    }
    let j = text.utf16_cu_to_char(next);
    super::edge::outer_grapheme(text.slice(i.min(j)..i.max(j)).chars()).then_some(next)
}

impl Store {
    fn early_arrow(&self, at: usize, right: bool) -> Option<Hit> {
        let doc = self.document.borrow();
        // Moving into the letter on this side of the caret cannot
        // cross a wrap. The opposite key may enter another row or run.
        let forward = !self.trailing.get();
        let next = doc.adjacent(at, forward).ok()?;
        let text = &doc.text;
        let index = text.utf16_cu_to_char(at);
        if (1..=64).contains(&at.abs_diff(next)) {
            let other = text.utf16_cu_to_char(next);
            let letter = text.slice(index.min(other)..index.max(other));
            if super::edge::letter_rtl(letter.chars()) == Some(right != forward)
                && doc.adjacent(next, !forward).ok() == Some(at)
                && self.direction_known(&doc, at, true)
            {
                return Some(Hit {
                    at: next,
                    trailing: forward,
                });
            }
        }
        if self.multiline {
            let at = inward(&doc, at, right, false)?;
            return self.direction_known(&doc, at, false).then_some(Hit {
                at,
                trailing: right,
            });
        }
        let neighbor = |forward| {
            let next = doc.adjacent(at, forward).ok()?;
            if next == at {
                // At the field edge, allow movement into LTR text only.
                return (right != forward).then_some((at, false));
            }
            let chars = text.chars_at(index);
            let outward = if forward { chars } else { chars.reversed() };
            let rtl = super::edge::rtl(outward, next.abs_diff(at), false)?;
            Some((next, rtl))
        };
        let (before, rtl) = neighbor(false)?;
        let (after, next_rtl) = neighbor(true)?;
        if rtl != next_rtl || !self.direction_known(&doc, at, false) {
            return None;
        }
        let forward = right != rtl;
        Some(Hit {
            at: if forward { after } else { before },
            trailing: forward,
        })
    }

    // UAX #9 I1 and I2 preserve a strong letter's direction inside
    // an embedding or isolate. Only an override can reverse the letter.
    fn direction_known(&self, doc: &crate::Document, at: usize, strong: bool) -> bool {
        let line = doc.text.char_to_line(doc.text.utf16_cu_to_char(at));
        if let Some((revision, number, restricted)) = self.direction_check.get() {
            if revision == doc.revision() && number == line {
                return strong || !restricted;
            }
        }
        let mut restricted = false;
        for c in doc.text.line(line).chunks().flat_map(str::chars) {
            match c {
                '\u{2028}' | '\u{2029}' | '\u{202d}' | '\u{202e}' => return false,
                '\u{202a}'..='\u{202c}' | '\u{2066}'..='\u{2069}' => restricted = true,
                _ => (),
            }
        }
        self.direction_check
            .set(Some((doc.revision(), line, restricted)));
        strong || !restricted
    }

    pub(super) fn arrow(
        &self,
        at: usize,
        right: bool,
        anchor: &mut usize,
        collapse: Option<Range<usize>>,
    ) -> Result<Hit> {
        let layout = self.key_layout();
        if let Some(range) = collapse {
            let boundary = Hit {
                at: if right { range.end } else { range.start },
                trailing: false,
            };
            if self.preparing() && !self.is_composing() {
                let doc = self.document.borrow();
                let text = &doc.text;
                let start = text.utf16_cu_to_char(range.start);
                let end = text.utf16_cu_to_char(range.end);
                if text.char_to_line(start) != text.char_to_line(end) {
                    // A hard break puts the endpoints on different rows.
                    if self.multiline {
                        return Ok(boundary);
                    }
                } else if layout.is_none() {
                    // A visible level-zero letter at either edge separates
                    // the two hits even if the intervening runs reverse.
                    let last = text.char(end - 1);
                    let inside_break = last == '\r' && text.get_char(end) == Some('\n');
                    if !inside_break
                        && (super::edge::base_letter(text.char(start))
                            || super::edge::base_letter(last))
                        && self.direction_known(&doc, at, false)
                    {
                        return Ok(Hit {
                            trailing: right,
                            ..boundary
                        });
                    }
                }
            }
            if let Some(view) = layout {
                let p = view.paragraph(at)?;
                if range.start >= p.start && range.end <= p.end() {
                    let (x1, y1, _) = p.position(range.start, false)?;
                    let (x2, y2, _) = p.position(range.end, true)?;
                    // Fallback fonts can give two hits on one line different
                    // heights. If the last hit is no farther right, check for
                    // a line break before treating it as a later row.
                    let forward = x2 > x1
                        || (y1 != y2
                            && view
                                .line_steps(p.number, range.start, true, 1)?
                                .is_some_and(|(stop, _)| stop < range.end));
                    let end = right == forward;
                    return Ok(Hit {
                        at: if end { range.end } else { range.start },
                        trailing: end,
                    });
                }
            } else if self.moved.get() || self.preparing() {
                return Err(TS_E_NOLAYOUT.into());
            }
            return Ok(boundary);
        }
        if let Some(view) = layout {
            return view.horizontal(self, at, right, anchor);
        }
        if self.preparing() && !self.is_composing() {
            return self
                .early_arrow(at, right)
                .ok_or_else(|| TS_E_NOLAYOUT.into());
        }
        if self.moved.get() || self.preparing() {
            return Err(TS_E_NOLAYOUT.into());
        }
        let at = self
            .document
            .borrow()
            .adjacent(at, right)
            .map_err(super::position)?;
        Ok(Hit {
            at,
            trailing: false,
        })
    }

    /// A navigation hint only. Paint still checks the size, font and target.
    pub fn caret_in_last_view(&self) -> bool {
        !self.moved.get()
            && self.layout.borrow().as_ref().is_some_and(|view| {
                view.revision == self.document.borrow().revision()
                    && view.paragraph(self.caret_offset()).is_ok()
            })
    }

    /// Text services can move the selection during the layout notification.
    /// Only publish a selection that still matches the last paint.
    pub fn painted_selection(&self) -> Option<(Range<usize>, usize)> {
        let view = self.painted_layout()?;
        let selection = self.selection();
        (selection == view.selection
            && self.active_end(&selection) == view.active_end
            && self.trailing.get() == view.trailing)
            .then_some((selection, view.active_end))
    }

    pub(super) fn active_end(&self, selection: &Range<usize>) -> usize {
        if self.style.get().ase == TS_AE_START {
            selection.start
        } else {
            selection.end
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Field, tsf::Font};

    fn layout_view(text: &str, font: Option<Font>) -> Layout {
        let document = Document::new(
            Field {
                session: 1,
                generation: 1,
                node: 1,
            },
            1,
            text,
        )
        .unwrap();
        let store = Store::multiline(HWND::default(), document);
        store.set_font(font).unwrap();
        let line = Line::new().unwrap();
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 400,
            bottom: 200,
        };
        Layout::build(
            &line,
            &store,
            (bounds, bounds),
            96,
            (&super::super::wheel::Wheel::default(), 0),
            1,
            Navigation::Paint,
        )
        .unwrap()
    }

    fn authored(size: f32, line_height: Option<f32>, spacing: f32) -> Font {
        Font::new(
            "Segoe UI",
            None,
            None,
            size,
            400,
            false,
            line_height,
            spacing,
        )
    }

    #[test]
    fn authored_pitch_places_lines_caret_and_selection() {
        // 14px on a 23px pitch, not the plain editor's 16/22.
        let view = layout_view("one\ntwo", Some(authored(14., Some(23.), 0.)));
        assert_eq!(view.pitch, 23.);
        let first = view.boxes(0..3).unwrap();
        let second = view.boxes(4..7).unwrap();
        assert_eq!(first.len(), 1, "{first:?}");
        assert_eq!(second.len(), 1, "{second:?}");
        assert_eq!(
            first[0].bottom - first[0].top,
            23,
            "selection height is the pitch"
        );
        assert_eq!(
            second[0].top - first[0].top,
            23,
            "lines stand one pitch apart"
        );
        let caret = view.caret(4).unwrap().unwrap();
        assert_eq!(caret.1, 23., "caret top follows the pitch");
        assert_eq!(caret.2, 23., "caret height is the pitch");
        // Without an authored face the plain editor stands.
        let plain = layout_view("one\ntwo", None);
        assert_eq!(plain.pitch, 22.);
        assert_eq!(plain.boxes(0..3).unwrap()[0].bottom, 22);
    }

    #[test]
    fn caret_advance_follows_authored_size_and_spacing() {
        let text = "hello world";
        let small = layout_view(text, Some(authored(14., None, 0.)));
        let large = layout_view(text, Some(authored(28., None, 0.)));
        let spaced = layout_view(text, Some(authored(14., None, 2.)));
        let end = |view: &Layout| view.caret(text.len()).unwrap().unwrap().0;
        assert!(
            end(&large) > end(&small) * 1.8,
            "28px caret {} vs 14px {}",
            end(&large),
            end(&small)
        );
        assert!(
            end(&spaced) > end(&small) + 15.,
            "letter-spacing advances the caret: {} vs {}",
            end(&spaced),
            end(&small)
        );
        // The selection rect ends where the caret stands.
        let selection = small.boxes(6..11).unwrap();
        assert_eq!(selection.len(), 1, "{selection:?}");
        assert!(
            (selection[0].right as f32 - end(&small)).abs() <= 1.,
            "selection right {} caret {}",
            selection[0].right,
            end(&small)
        );
        // Natural pitch at 14px is under the authored 23px.
        assert!(small.pitch < 23., "natural pitch {}", small.pitch);
    }
}
