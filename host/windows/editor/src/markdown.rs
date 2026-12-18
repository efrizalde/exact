//! Markdown source stays editable at every UTF-16 offset. Empty lines
//! separate independent parses unless they lie inside a fenced block.
use crate::{Decoration, Document};
use exact_markdown as md;
use ropey::{Rope, RopeSlice};
use std::ops::Range;

const CODE: u32 = 0x126553ff;
const GROUP: usize = 32;

fn style(source: &str) -> md::Styled {
    // Reveal all syntax. A hidden delimiter would change TSF hit testing.
    md::style(
        source,
        Some(md::Range::new(0, source.encode_utf16().count() as u32)),
    )
}

// Each rope has one character per hard line. Newlines in blocks mark
// empty lines outside fences. Keep the parser's fence and code lines
// here so a group can end at each one without losing its context.
const FENCE: char = 'f';
const BODY: char = 'c';
// The next line starts a list item. Its marker protects this boundary.
const ITEM: char = 'i';

#[derive(Clone, Default)]
pub(super) struct Index {
    blocks: Rope,
    groups: Rope,
}

fn around(index: &Rope, line: usize) -> Range<usize> {
    let i = index.char_to_line(line);
    index.line_to_char(i)..index.line_to_char(i + 1)
}

fn lines(text: &Rope, range: Range<usize>) -> RopeSlice<'_> {
    text.slice(text.line_to_char(range.start)..text.line_to_char(range.end))
}

fn empty(line: RopeSlice<'_>) -> bool {
    line == "\n" || line == "\r\n"
}

impl Index {
    // No inline markup is active inside a fence. Check the resulting
    // lines, since even a deletion or a join can form a closer.
    fn retain_code(&mut self, text: &Rope, old: Range<usize>) -> bool {
        let end = text.len_lines() - (self.blocks.len_chars() - old.end);
        if !self.blocks.slice(old.clone()).chars().all(|c| c == BODY)
            || possible_fence(&lines(text, old.start..end).to_string())
        {
            return false;
        }
        if end != old.end {
            let size = end - old.start;
            self.blocks.remove(old.clone());
            self.blocks
                .insert(old.start, &BODY.to_string().repeat(size));
            self.groups.remove(old.clone());
            self.groups.insert(old.start, &"\n".repeat(size));
        }
        true
    }

    // A split or join within one proven group shifts the suffix without
    // changing its breaks. Recheck new text before trusting either edge.
    fn retain(&mut self, text: &Rope, group: Range<usize>, list: bool) -> bool {
        let end = text.len_lines() - (self.blocks.len_chars() - group.end);
        let size = end - group.start;
        if size > 2 * GROUP {
            return false;
        }
        let part = lines(text, group.start..end);
        let last = self.blocks.char(group.end - 1);
        if part.lines().take(size - 1).any(empty) || empty(part.line(size - 1)) != (last == '\n') {
            return false;
        }
        let spaces = || " ".repeat(size - 1);
        let marks = if list {
            let Some(marks) = items(part, spaces()) else {
                return false;
            };
            marks
        } else if independent(&part.to_string()) {
            if size == group.len() {
                return true;
            }
            spaces()
        } else {
            return false;
        };
        // The last break belongs to the unchanged suffix.
        let before = group.start..group.end - 1;
        if self.blocks.slice(before.clone()) != marks {
            self.blocks.remove(before.clone());
            self.blocks.insert(group.start, &marks);
            self.groups.remove(before);
            self.groups.insert(group.start, &marks.replace(ITEM, "\n"));
        }
        true
    }

    pub fn new(text: &Rope) -> Self {
        let mut index = Self::default();
        index.update(text, (0, 0));
        index
    }

    pub fn update(&mut self, text: &Rope, (first, last): (usize, usize)) {
        let block = around(&self.blocks, first);
        let mut group = around(&self.groups, first);
        if group != block {
            let retained = match self.blocks.char(group.end - 1) {
                FENCE => false,
                BODY => self.retain_code(text, first..last + 1),
                end => {
                    let item = group.start > 0 && self.blocks.char(group.start - 1) == ITEM;
                    let list = item || end == ITEM;
                    if list && last < block.end {
                        // Losing the marker can join the previous item. A
                        // deletion can also span the break before the next.
                        if item && first == group.start {
                            group.start = around(&self.groups, first - 1).start;
                        }
                        group.end = around(&self.groups, last).end;
                    }
                    last < group.end && self.retain(text, group, list)
                }
            };
            if retained {
                return;
            }
        }

        let start = block.start;
        let mut end = around(&self.blocks, last).end;
        loop {
            let next = text.len_lines() - (self.blocks.len_chars() - end);
            let part = lines(text, start..next);
            let breaks = restarts(part, next - start);
            if next == text.len_lines() || breaks.ends_with('\n') {
                let (blocks, groups) = groups(part, &breaks);
                self.blocks.remove(start..end);
                self.blocks.insert(start, &blocks);
                self.groups.remove(start..end);
                self.groups.insert(start, &groups);
                return;
            }
            // A missing separator or a newly open fence can invalidate
            // later breaks. Double the search to bound repeated parsing.
            let probe = (end + (next - start) - 1).min(self.blocks.len_chars() - 1);
            end = around(&self.blocks, probe).end;
        }
    }
}

// A hard break supplies whitespace, which ends a bare URL. Count both
// halves of each actual pair. An unused marker or bracket could still
// match across the break.
fn independent(source: &str) -> bool {
    let mut markers = 0;
    let mut brackets = 0;
    for byte in source.bytes() {
        match byte {
            b'[' | b']' => brackets += 1,
            b'\\' | b'<' | b'>' | b'|' => return false,
            b'`' | b'*' | b'_' | b'~' => markers += 1,
            _ => {}
        }
    }
    if possible_fence(source) {
        return false;
    }
    if markers == 0 && brackets == 0 && !source.contains("://") {
        return true;
    }
    let parsed = style(source);
    // A URL on a line by itself can become an embed only after a split.
    if brackets != 2 * parsed.links.len()
        || parsed
            .paragraphs
            .iter()
            .any(|p| p.kind == md::ParagraphKind::Embed)
    {
        return false;
    }
    // Code delimiters include padding spaces. Counting those spaces as
    // markers can conceal an unmatched opener elsewhere in the group.
    let units: Vec<_> = source.encode_utf16().collect();
    let paired = parsed
        .delimiters
        .iter()
        .flat_map(|(open, close)| [open, close])
        .map(|range| {
            units[range.start as usize..range.end as usize]
                .iter()
                .filter(|&&unit| unit != u16::from(b' '))
                .count()
        })
        .sum::<usize>();
    markers == paired
}

// An item can continue across lines, but its inline formatting cannot
// reach the next item. Tables and fences can hide a list marker.
fn items(text: RopeSlice<'_>, mut marks: String) -> Option<String> {
    let source = text.to_string();
    if source.contains('|') || possible_fence(&source) {
        return None;
    }
    for (i, raw) in source.split_terminator('\n').skip(1).enumerate() {
        if md::starts_list_item(raw.strip_suffix('\r').unwrap_or(raw)) {
            marks.replace_range(i..i + 1, "i");
        }
    }
    Some(marks)
}

fn groups(text: RopeSlice<'_>, breaks: &str) -> (String, String) {
    let mut blocks = breaks.to_owned();
    let mut marks = breaks.to_owned();
    let mut start = 0;
    for block in breaks.split_inclusive('\n') {
        let end = start + block.len();
        let chunks = (start..end).step_by(GROUP);
        if block.len() > 2 * GROUP
            && chunks.clone().all(|line| {
                let lo = text.line_to_char(line);
                let hi = text.line_to_char((line + GROUP).min(end));
                independent(&text.slice(lo..hi).to_string())
            })
        {
            for line in chunks.skip(1) {
                marks.replace_range(line - 1..line, "\n");
            }
        } else if block.len() > 2 * GROUP && !block.contains([FENCE, BODY]) {
            let part = text.slice(text.line_to_char(start)..text.line_to_char(end));
            if let Some(items) = items(part, block.to_owned()) {
                blocks.replace_range(start..end, &items);
                marks.replace_range(start..end, &items.replace(ITEM, "\n"));
            }
        }
        start = end;
    }
    (blocks, marks.replace([FENCE, BODY], "\n"))
}

fn possible_fence(source: &str) -> bool {
    source.contains("```") || source.contains("~~~")
}

fn restarts(text: RopeSlice<'_>, count: usize) -> String {
    let source = text.to_string();
    let parsed = if possible_fence(&source) {
        style(&source)
    } else {
        md::Styled::default()
    };
    let mut fences = parsed
        .paragraphs
        .iter()
        .filter(|p| p.kind == md::ParagraphKind::Fence)
        .map(|p| p.range.start as usize)
        .peekable();
    let mut inside = false;
    let mut start = 0;
    let mut cuts = String::with_capacity(count);
    for line in text.lines().take(count) {
        cuts.push(if fences.next_if_eq(&start).is_some() {
            inside = !inside;
            FENCE
        } else if inside {
            BODY
        } else if empty(line) {
            '\n'
        } else {
            ' '
        });
        start += line.len_utf16_cu();
    }
    cuts
}

impl Document {
    pub fn with_markdown(mut self) -> Self {
        self.markdown = Some(Index::new(&self.text));
        self
    }

    pub fn markdown(&self) -> Option<Markdown> {
        Some(Markdown {
            index: self.markdown.clone()?,
            text: self.text.clone(),
            lines: 0..0,
            styled: md::Styled::default(),
        })
    }
}

/// A layout pass shares the document's rope and parses each contiguous
/// group of visible lines together, even when layout starts in the middle.
pub struct Markdown {
    index: Index,
    text: Rope,
    lines: Range<usize>,
    styled: md::Styled,
}

impl Markdown {
    pub fn context(&self, line: usize) -> Range<usize> {
        around(&self.index.groups, line)
    }

    pub fn line(&mut self, number: usize) -> Vec<Decoration> {
        let units = crate::content(self.text.line(number)).len_utf16_cu();
        if units == 0 {
            return Vec::new();
        }
        if self.index.blocks.char(number) == BODY {
            return vec![Decoration {
                range: 0..units,
                rgba: CODE,
                ..Decoration::default()
            }];
        }
        if !self.lines.contains(&number) {
            self.lines = self.context(number);
            self.styled = style(&lines(&self.text, self.lines.clone()).to_string());
        }
        let position = |n| self.text.char_to_utf16_cu(self.text.line_to_char(n));
        let start = position(number) - position(self.lines.start);
        let end = start + units;
        let mut runs = Vec::new();
        let blocks = &self.styled.paragraphs;
        let first = blocks.partition_point(|p| p.range.end as usize <= start);
        if let Some(heading) = blocks.get(first).filter(|p| {
            matches!(p.kind, md::ParagraphKind::Heading(_)) && (p.content as usize) < end
        }) {
            runs.push(Decoration {
                range: (heading.content as usize - start)..end - start,
                rgba: 0x203b60ff,
                bold: true,
                ..Decoration::default()
            });
        }
        let spans = &self.styled.spans;
        let first = spans.partition_point(|s| s.range.end as usize <= start);
        for span in &spans[first..] {
            let lo = start.max(span.range.start as usize);
            let hi = end.min(span.range.end as usize);
            if lo >= hi {
                break;
            }
            let rgba = match span.style {
                s if s & md::MARKER != 0 => 0x596679ff,
                s if s & md::CODE != 0 => CODE,
                s if s & (md::LINK | md::IMAGE) != 0 => 0x1558b2ff,
                _ => 0x713d97ff,
            };
            runs.push(Decoration {
                range: lo - start..hi - start,
                rgba,
                italic: span.style & md::ITALIC != 0,
                strike: span.style & md::STRIKE != 0,
                bold: span.style & md::BOLD != 0,
            });
        }
        runs
    }
}
