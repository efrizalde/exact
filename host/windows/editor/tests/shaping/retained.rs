use super::{analyzer, handles::handles, reference, Run};
use exact_layout::{self as api, Shaper};
use exact_text::{
    edit::{EditReceipt, ParagraphState},
    lines::Settings,
};
use std::ops::Range;

// Each four-byte word names its own handle to the same face. Several
// preparation windows have identical text but refer to different words.
struct Words<'a> {
    run: Run<'a>,
    window: Range<usize>,
    ids: Vec<usize>,
}

impl Shaper for Words<'_> {
    fn fallback_is_edit_local(&self) -> bool {
        true
    }

    fn fallback_window(
        &mut self,
        text: &str,
        target: Range<usize>,
        style: &api::FontStyle,
        _: api::Lang,
    ) -> Vec<(Range<usize>, api::FontId)> {
        assert_eq!(text.len(), self.window.len());
        let mut ranges = Vec::new();
        let mut at = 0;
        while at < target.len() {
            let offset = self.window.start + target.start + at;
            let end = (at + 4 - offset % 4).min(target.len());
            let id = api::FontId(self.ids[offset / 4] as u32 + 1);
            ranges.push((at..end, id.at_size(style.size)));
            at = end;
        }
        ranges
    }

    fn fallback(
        &mut self,
        text: &str,
        style: &api::FontStyle,
        lang: api::Lang,
    ) -> Vec<(Range<usize>, api::FontId)> {
        self.run.fallback(text, style, lang)
    }

    fn shape(&mut self, q: &api::ShapeRequest<'_>) -> api::ShapedRun {
        self.run.request(q).unwrap()
    }

    fn metrics(&mut self, font: api::FontId) -> api::FontMetrics {
        self.run.metrics(font)
    }

    fn word_boundaries(&mut self, _: &str, _: api::Lang) -> Option<api::Segmentation> {
        None
    }

    fn capabilities(&self) -> api::ShaperCapabilities {
        self.run.capabilities()
    }
}

#[test]
fn seeded_insertions_preserve_the_handles_of_shifted_words() -> Result<(), String> {
    const WIDTH: i32 = 240;
    let mut text = "cat ".repeat(128);
    let face =
        reference::layout(&text.encode_utf16().collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    let mut host = Words {
        run: analyzer(&face),
        window: 0..text.len(),
        ids: (0..128).collect(),
    };
    let build = |text: &str, host: &mut Words<'_>| {
        host.window = 0..text.len();
        let mut style = api::TextStyle {
            white_space: api::WhiteSpace::PreWrap,
            ..Default::default()
        };
        style.font.size = host.run.size;
        ParagraphState::new(
            text.into(),
            style,
            Settings {
                width: api::LayoutUnit::from_raw(WIDTH * 64),
                ..Default::default()
            },
            api::Epoch(0),
            host,
            None,
        )
        .unwrap()
    };
    let mut state = build(&text, &mut host);
    let mut retried = false;
    let mut kept = false;
    let pasted = "cat ".repeat(1025);
    for (i, (word, removed, replacement)) in [
        (68, 1, "dog "),
        (26, 0, "cat "),
        (91, 1, ""),
        (68, 1, "cat "),
        (40, 1, "cat dog "),
        (40, 2, "cat "),
        (26, 0, pasted.as_str()),
        (26, pasted.len() / 4, ""),
    ]
    .into_iter()
    .enumerate()
    {
        let range = word * 4..(word + removed) * 4;
        text.replace_range(range.clone(), replacement);
        let old = &host.ids;
        let tail = old.len() - word - removed;
        let count = text.len() / 4;
        let (ids, slots) = handles(old, count, word, tail);
        assert_eq!(ids[..word], old[..word]);
        assert_eq!(ids[count - tail..], old[old.len() - tail..]);
        for (slot, &id) in ids.iter().enumerate() {
            assert_eq!(slots[id], slot);
        }
        host.ids = ids;
        let mut attempts = 0;
        let mut prepared = 0;
        state
            .apply_located(
                EditReceipt {
                    range,
                    new_text: replacement.into(),
                    epoch: api::Epoch(i as u64 + 1),
                },
                &mut host,
                None,
                None,
                |host, window| {
                    attempts += 1;
                    prepared += window.len();
                    host.window = window;
                },
            )
            .unwrap();
        eprintln!(
            "edit {i}, attempts {attempts}, prepared {prepared}, final window {:?} of {} bytes",
            host.window,
            text.len()
        );
        assert!(prepared <= 2 * (text.len() - host.window.start));
        if replacement.len() == pasted.len() {
            assert!(attempts <= 2, "a large paste took {attempts} attempts");
        }
        retried |= attempts > 1;
        kept |= host.window.start > 0 && host.window.end < text.len();
        let fresh = build(&text, &mut host);
        let native =
            reference::render(&text.encode_utf16().collect::<Vec<_>>(), Some(WIDTH as f32))
                .map_err(|e| e.to_string())?;
        assert_eq!(state.lines().len(), fresh.lines().len());
        let starts: Vec<_> = state.lines().iter().map(|l| l.source.start).collect();
        assert_eq!(starts, native.lines);
        for (line, expected) in state.lines().iter().zip(fresh.lines()) {
            assert_eq!(line, expected);
            assert!(line.shape_failure.is_none());
            for g in &line.glyphs {
                let at = g.source.start;
                assert_eq!(g.font.0 as usize, host.ids[at / 4] + 1);
                let glyph = native.glyphs[native.map[at]];
                assert_eq!(g.glyph.id, u32::from(glyph.id));
                assert_eq!(g.glyph.advance, glyph.advance);
            }
        }
    }
    assert!(retried && kept);
    Ok(())
}
