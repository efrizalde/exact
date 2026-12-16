//! Toolbar facts derived from Markdown, never from an application selection slot.

use crate::block::{Block, BlockKind, B};
use crate::offsets::Offsets;
use crate::style::Analysis;
use crate::{Range, BOLD, CODE, ITALIC, LINK, STRIKE};

/// The small `select` event record; offsets remain owned by the editor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Common formats as space-separated tokens: inline command names,
    /// `heading1` through `heading6`, `bullet`, `ordered`, `task`, `quote`, `codeblock`.
    pub formats: String,
    /// The selected content spans different formats or link targets.
    pub mixed: bool,
    /// The common link target, or empty when there is none or it is mixed.
    pub link: String,
    /// Space-separated command names unavailable in a fenced code block.
    pub unavailable: String,
}

fn block_formats(kind: &BlockKind, quote: u8) -> Vec<String> {
    let mut out = match kind {
        BlockKind::Heading(n) => vec![format!("heading{n}")],
        BlockKind::Bullet => vec!["bullet".into()],
        BlockKind::Ordered => vec!["ordered".into()],
        BlockKind::Task(_) => vec!["task".into()],
        BlockKind::Code | BlockKind::Fence => vec!["codeblock".into()],
        _ => vec![],
    };
    if quote > 0 {
        out.push("quote".into());
    }
    out
}

type Sample<'a> = (u8, &'a str, &'a Block);

pub(crate) fn samples<'a>(source: &str, sel: &B, a: &'a Analysis) -> Vec<Sample<'a>> {
    let mut samples = Vec::new();
    let mut spans = a.spans.iter().peekable();
    let mut hidden = a.hidden.iter().peekable();
    for b in &a.blocks {
        if b.range.start > sel.end || b.range.end < sel.start {
            continue;
        }
        if sel.is_empty() {
            let mut flags = 0;
            let mut href = "";
            let inner = a
                .constructs
                .iter()
                .map(|c| (&c.inner, c.kind, c.href.as_deref().unwrap_or_default()));
            let runs = a.spans.iter().map(|(r, f, h)| (r, *f, h.as_str()));
            for (r, style, target) in inner.chain(runs) {
                if r.start <= sel.start && sel.start <= r.end {
                    flags |= style;
                    if style & LINK != 0 {
                        href = target;
                    }
                }
            }
            samples.push((flags, href, b));
            continue;
        }
        let count = samples.len();
        // Match inline edits: sample the content, skipping line breaks and block prefixes.
        let mut at = sel.start;
        for line in &b.content {
            let text = &source[line.clone()];
            at = at.max(line.end - text.trim_start().len());
            let end = sel.end.min(line.start + text.trim_end().len());
            while at < end {
                if let Some(r) = hidden.next_if(|r| r.start <= at) {
                    at = at.max(r.end);
                    continue;
                }
                while spans.next_if(|(r, _, _)| r.end <= at).is_some() {}
                let next = spans.peek();
                if let Some((r, flags, target)) = next.filter(|(r, _, _)| r.start <= at) {
                    samples.push((*flags, target, b));
                    at = r.end;
                } else {
                    samples.push((0, "", b));
                    at = next.map_or(end, |(r, _, _)| r.start);
                }
            }
        }
        if samples.len() == count && b.range.start < sel.end && sel.start < b.range.end {
            samples.push((0, "", b));
        }
    }
    samples
}

/// Read common formatting and link facts at a source-relative UTF-16 selection.
/// Mixed selections report only common formats, and a mixed link has no target.
pub fn selection(source: &str, selection: Range) -> Selection {
    let sel = Offsets::new(source).range8(selection);
    let a = crate::style::analyze_selection(source, &sel);
    let samples = samples(source, &sel, &a);
    let Some(&(mut flags, mut link, first)) = samples.first() else {
        return Selection::default();
    };
    let mut blocks = block_formats(&first.kind, first.quote);
    let mut mixed = false;
    let mut fenced = false;
    let relevant = BOLD | ITALIC | CODE | STRIKE | LINK;
    for (style, target, block) in samples {
        if block.kind != first.kind || block.quote != first.quote {
            let names = block_formats(&block.kind, block.quote);
            mixed |= blocks != names;
            blocks.retain(|b| names.contains(b));
        }
        fenced |= matches!(block.kind, BlockKind::Code | BlockKind::Fence);
        mixed |= (flags ^ style) & relevant != 0 || target != link;
        flags &= style;
        if target != link {
            link = "";
        }
    }
    let mut formats: Vec<String> = [
        (BOLD, "bold"),
        (ITALIC, "italic"),
        (CODE, "code"),
        (STRIKE, "strike"),
        (LINK, "link"),
    ]
    .into_iter()
    .filter(|(bit, _)| flags & bit != 0)
    .map(|(_, name)| name.into())
    .collect();
    formats.extend(blocks);
    Selection {
        formats: formats.join(" "),
        mixed,
        link: link.into(),
        unavailable: if fenced {
            "bold italic code strike link heading bullet ordered task quote footnote figure toggleTask".into()
        } else {
            String::new()
        },
    }
}
