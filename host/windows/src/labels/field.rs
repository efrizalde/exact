//! A field's text in its authored face: the same DirectWrite layout
//! measures and paints the value, caret, selection, IME composition,
//! and decoration spans, so none of them follow the bitmap strike.
//! A family the plan ships resolves through the plan collection; a
//! missing one already fell back to its Windows face in `fonts`, and
//! a layout that cannot be made declines to the bitmap field.

use super::*;
use display::frame::SQUARE;
use display::paint::{Field, FieldStyle};
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;

/// The gap inside a field's frame, as the shared painter insets it.
const PAD: i32 = 4;

fn label_style(field: &FieldStyle) -> Style {
    Style {
        size: field.size,
        weight: field.weight,
        italic: field.italic,
        underline: false,
        strike: false,
        rtl: field.rtl,
        // A field keeps its spaces and breaks only where its value
        // does; a long line scrolls to its caret instead of wrapping.
        space: WhiteSpace::Pre,
        family: field.family,
        line_height: field.line_height,
        spacing: field.spacing,
        leading: 0.,
        clamp: 0,
    }
}

fn units(text: &str, chars: usize) -> u32 {
    text.chars()
        .take(chars)
        .map(|ch| ch.len_utf16() as u32)
        .sum()
}

/// The caret's place in a layout: x, line top, and line height.
fn position(layout: &IDWriteTextLayout, at: u32) -> Result<(f32, f32, f32)> {
    let (mut x, mut y) = (0., 0.);
    let mut hit = DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        layout.HitTestTextPosition(at, false, &mut x, &mut y, &mut hit)?;
    }
    Ok((x, y, hit.height))
}

/// One rectangle per visual line a range covers.
pub(super) fn range(
    layout: &IDWriteTextLayout,
    from: u32,
    to: u32,
) -> Result<Vec<DWRITE_HIT_TEST_METRICS>> {
    if from >= to {
        return Ok(Vec::new());
    }
    let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); 4];
    let mut count = 0;
    let query = |hits: &mut [DWRITE_HIT_TEST_METRICS], count: &mut u32| unsafe {
        layout.HitTestTextRange(from, to - from, 0., 0., Some(hits), count)
    };
    if let Err(e) = query(&mut hits, &mut count) {
        if e.code() != HRESULT::from_win32(ERROR_INSUFFICIENT_BUFFER.0) {
            return Err(e);
        }
        hits.resize(count as usize, Default::default());
        query(&mut hits, &mut count)?;
    }
    hits.truncate(count as usize);
    Ok(hits)
}

/// A layout's pitch and whole height: the authored line-height
/// where one stands, else the face's natural line height.
fn layout_pitch(layout: &IDWriteTextLayout) -> Result<(f32, f32)> {
    unsafe {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let mut lines = vec![DWRITE_LINE_METRICS::default(); (metrics.lineCount as usize).max(1)];
        let mut count = lines.len() as u32;
        layout.GetLineMetrics(Some(&mut lines), &mut count)?;
        Ok((
            lines.first().map_or(metrics.height, |line| line.height),
            metrics.height,
        ))
    }
}

impl Measurer {
    fn field_layout(&self, text: &str, style: &FieldStyle) -> Result<IDWriteTextLayout> {
        self.layout(text, &label_style(style), (16_777_216., 16_777_216.))
    }

    /// The caret's place in the field's face (x, line top, line
    /// height), for clicks and the IME window. The layout is kept
    /// for the next offset in the same text, which a click asks
    /// for in turn.
    pub fn caret_pos(
        &self,
        text: &str,
        at: usize,
        style: FieldStyle,
    ) -> Option<(f32, f32, f32)> {
        let layout = {
            let mut cache = self.caret_cache.borrow_mut();
            match &*cache {
                Some((saved, face, layout)) if saved == text && *face == style => layout.clone(),
                _ => {
                    let layout = self.field_layout(text, &style).ok()?;
                    *cache = Some((text.to_owned(), style, layout.clone()));
                    layout
                }
            }
        };
        position(&layout, units(text, at)).ok()
    }

    /// The family a plan stack resolves to, its collection where the
    /// face shipped with the plan, and the keepalive that holds the
    /// shipped files behind that collection. A missing family
    /// resolves to its Windows face with no collection.
    pub fn resolved_family(
        &self,
        family: u16,
    ) -> (
        String,
        Option<IDWriteFontCollection>,
        Option<Rc<dyn std::any::Any>>,
    ) {
        let choice = self.fonts.choice(family);
        let custom = choice.custom().then(|| self.fonts.collection()).flatten();
        (
            choice.label(),
            custom.cloned(),
            custom.map(|_| Rc::clone(&self.fonts) as Rc<dyn std::any::Any>),
        )
    }
}

impl Labels {
    pub(super) fn paint_field(&mut self, frame: &mut Frame, field: Field<'_>) -> Result<()> {
        let layout = self.measure.field_layout(field.text, &field.style)?;
        let (pitch, total) = layout_pitch(&layout)?;
        let within = field.rect.inset([1, PAD, 1, PAD]);
        let clip = self.grid.clip(field.clip.within(within));
        let (sx, sy) = self.grid.scale();
        let caret = field
            .caret
            .map(|at| position(&layout, units(field.text, at)))
            .transpose()?;
        // A text too long for the field moves left to show its
        // caret; its line box centres in the field, moving up only
        // to keep a caret below the fold in view.
        let left =
            within.x as f32 - caret.map_or(0., |(x, _, _)| (x + 2. - within.w as f32).max(0.));
        let mut top = field.rect.y as f32 + ((field.rect.h as f32 - total) / 2.).max(0.);
        if let Some((_, y, _)) = caret {
            top = top.min(field.rect.y as f32 + field.rect.h as f32 - 1. - (y + pitch));
        }
        let device = |x: f32, y: f32, w: f32, h: f32| {
            let (x0, y0) = ((x * sx).round() as i32, (y * sy).round() as i32);
            Rect {
                x: x0,
                y: y0,
                w: ((x + w) * sx).round() as i32 - x0,
                h: ((y + h) * sy).round() as i32 - y0,
            }
        };
        let fill = |frame: &mut Frame, x: f32, y: f32, w: f32, h: f32, ink: u32| {
            frame.fill(device(x, y, w, h), SQUARE, clip, ink);
        };
        if let Some((from, to)) = field.selection {
            for hit in range(&layout, units(field.text, from), units(field.text, to))? {
                fill(
                    frame,
                    left + hit.left,
                    top + hit.top,
                    hit.width,
                    hit.height,
                    field.selection_ink,
                );
            }
        }
        for span in field.spans {
            if let Some(background) = span.background {
                for hit in range(&layout, span.start, span.end)? {
                    fill(
                        frame,
                        left + hit.left,
                        top + hit.top,
                        hit.width,
                        hit.height,
                        background,
                    );
                }
            }
        }
        if let Some((from, to)) = field.composition {
            for hit in range(&layout, units(field.text, from), units(field.text, to))? {
                fill(
                    frame,
                    left + hit.left,
                    top + hit.top + hit.height - 2.,
                    hit.width,
                    1.,
                    field.caret_ink,
                );
            }
        }
        let ink = |layout: IDWriteTextLayout, x: f32, y: f32, colour: u32, bounds: Rect| {
            let [r, g, b, _a] = colour.to_be_bytes().map(|v| f32::from(v) / 255.);
            Ink {
                chips: Vec::new(),
                links: Vec::new(),
                link_colour: D2D1_COLOR_F::default(),
                muted: Vec::new(),
                muted_colour: D2D1_COLOR_F::default(),
                layout,
                transform: Matrix3x2::scale(sx, sy) * Matrix3x2::translation(x * sx, y * sy),
                color: D2D1_COLOR_F { r, g, b, a: 1. },
                opacity: colour & 255,
                clip,
                bounds,
                at: 0,
            }
        };
        if !field.text.is_empty() && field.ink & 255 != 0 {
            let bounds = clip.rect.intersect(frame.bounds());
            if !bounds.is_empty() {
                let text = ink(layout.clone(), left, top, field.ink, bounds);
                self.paint(frame, &text)?;
            }
        }
        // A span's own colour paints its text again over the value.
        // Its first line carries the colour; a span is one line's
        // mark in the plans that declare them.
        for span in field.spans {
            let Some(colour) = span.color.filter(|c| c & 255 != 0) else {
                continue;
            };
            let hits = range(&layout, span.start, span.end)?;
            let Some(hit) = hits.first() else {
                continue;
            };
            let mut units_at = 0u32;
            let (mut from, mut to) = (None, None);
            for (at, ch) in field.text.char_indices() {
                if units_at == span.start {
                    from = Some(at);
                }
                if units_at == span.end {
                    to = Some(at);
                }
                units_at += ch.len_utf16() as u32;
            }
            if units_at == span.end {
                to = Some(field.text.len());
            }
            let (Some(from), Some(to)) = (from, to) else {
                continue;
            };
            if from >= to {
                continue;
            }
            let span_layout = self
                .measure
                .field_layout(&field.text[from..to], &field.style)?;
            let bounds = device(left + hit.left, top + hit.top, hit.width, hit.height)
                .intersect(frame.bounds());
            if bounds.is_empty() {
                continue;
            }
            let text = ink(span_layout, left + hit.left, top + hit.top, colour, bounds);
            self.paint(frame, &text)?;
        }
        for span in field.spans {
            if !span.underline && !span.strike {
                continue;
            }
            let colour = span.color.unwrap_or(field.caret_ink);
            for hit in range(&layout, span.start, span.end)? {
                if span.underline {
                    fill(
                        frame,
                        left + hit.left,
                        top + hit.top + hit.height - 2.,
                        hit.width,
                        1.,
                        colour,
                    );
                }
                if span.strike {
                    fill(
                        frame,
                        left + hit.left,
                        top + hit.top + hit.height / 2.,
                        hit.width,
                        1.,
                        colour,
                    );
                }
            }
        }
        if let Some((x, y, height)) = caret {
            fill(
                frame,
                left + x,
                top + y + 1.,
                1.,
                (height - 2.).max(1.),
                field.caret_ink,
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_plan::builder::{Face, PlanBuilder};
    use exact_plan::StackMemberKind;
    use std::path::PathBuf;

    fn shipped() -> Measurer {
        let mut builder = PlanBuilder::new(0xdead_beef, 0x1234);
        let declared = builder.font_family(
            "Inter Variable",
            &[Face {
                source: "assets/fonts/InterVariable.ttf",
                weight: [400, 400],
                stretch: [1000, 1000],
                italic: false,
            }],
        );
        builder.font_stack(&[
            (StackMemberKind::Family, Some(declared)),
            (StackMemberKind::SansSerif, None),
        ]);
        let plan = builder.finish().unwrap();
        if std::env::var_os("EXACT_WINDOWS_FONTS").is_some() {
            Measurer::with_plan(&plan).unwrap()
        } else {
            let fixtures =
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/tests/fixtures");
            Measurer::with_font_dirs(&plan, &[fixtures]).unwrap()
        }
    }

    fn face(line_height: Option<f32>) -> FieldStyle {
        FieldStyle {
            size: 14.,
            family: 8,
            line_height,
            ..Default::default()
        }
    }

    #[test]
    fn field_pitch_is_the_authored_line_height() {
        let measure = shipped();
        let layout = measure
            .field_layout("one\ntwo\nthree", &face(Some(23.)))
            .unwrap();
        let (pitch, total) = layout_pitch(&layout).unwrap();
        assert!((pitch - 23.).abs() < 0.01, "pitch {pitch}");
        assert!((total - 69.).abs() < 0.01, "total {total}");
        // The second line's caret stands one pitch below the first.
        let first = position(&layout, 0).unwrap();
        let second = position(&layout, 4).unwrap();
        assert!(
            (second.1 - first.1 - 23.).abs() < 0.01,
            "{first:?} {second:?}"
        );
        // Without an authored pitch the shipped face's natural
        // height stands, well under 23px at 14px.
        let natural = measure.field_layout("one\ntwo", &face(None)).unwrap();
        assert!(layout_pitch(&natural).unwrap().0 < 21.);
    }

    #[test]
    fn field_caret_x_advances_in_the_shipped_face() {
        let measure = shipped();
        let text = "hello world";
        let xs: Vec<f32> = (0..=text.len())
            .map(|at| measure.caret_pos(text, at, face(None)).unwrap().0)
            .collect();
        assert_eq!(xs[0], 0.);
        assert!(
            xs.windows(2).all(|pair| pair[1] > pair[0]),
            "caret advances each character: {xs:?}"
        );
        // The shipped face measures differently from the Segoe UI
        // fallback the same stack gets without shipped files: the
        // caret follows the painted face, not a fixed strike.
        let system = Measurer::new().unwrap();
        let fallback = system.caret_pos(text, text.len(), face(None)).unwrap().0;
        assert!(
            (xs[text.len()] - fallback).abs() > 0.5,
            "shipped {} vs fallback {fallback}",
            xs[text.len()]
        );
        // Letter-spacing is part of the advance.
        let spaced = FieldStyle {
            spacing: 2.,
            ..face(None)
        };
        let wide = measure.caret_pos(text, text.len(), spaced).unwrap().0;
        assert!(
            wide > xs[text.len()] + 15.,
            "spaced {wide} plain {}",
            xs[text.len()]
        );
    }

    #[test]
    fn field_selection_rect_covers_its_range_at_pitch() {
        let measure = shipped();
        let text = "hello world";
        let layout = measure.field_layout(text, &face(Some(20.))).unwrap();
        let hits = range(&layout, 6, 11).unwrap();
        assert_eq!(hits.len(), 1, "{hits:?}");
        let hit = hits[0];
        let from = measure.caret_pos(text, 6, face(Some(20.))).unwrap().0;
        let to = measure.caret_pos(text, 11, face(Some(20.))).unwrap().0;
        assert!(
            (hit.left - from).abs() < 0.01,
            "left {} caret {from}",
            hit.left
        );
        assert!(
            (hit.left + hit.width - to).abs() < 0.01,
            "right {} caret {to}",
            hit.left + hit.width
        );
        assert!((hit.height - 20.).abs() < 0.01, "height {}", hit.height);
        // A composition range underlines at the same pitch.
        let marked = range(&layout, 0, 5).unwrap();
        assert_eq!(marked.len(), 1);
        assert!((marked[0].height - 20.).abs() < 0.01);
    }
}
