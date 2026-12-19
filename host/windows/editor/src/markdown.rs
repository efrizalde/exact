//! Markdown source stays editable at every UTF-16 offset. Parsing can
//! restart after a closing fence or a blank line outside a fence.
use crate::{Decoration, Document};
use exact_markdown as md;
use ropey::{Rope, RopeSlice};
use std::ops::Range;

const CODE: u32 = 0x126553ff;
const GROUP: usize = 32;

fn style(source: &str) -> md::Styled {
    // Reveal all syntax. A hidden delimiter would change TSF hit testing.
    let end = source.encode_utf16().count() as u32;
    md::style(source, Some(md::Range::new(0, end)))
}

// Each rope has one character per hard line. Newlines in blocks mark
// safe restarts. Code lines and table rows can stand alone for layout.
// Keep them with their opener in the block index for structural edits.
const FENCE: char = 'f';
const BODY: char = 'c';
const RULE: char = 'r';
const ROW: char = 't';
// A marker on the next line ends the current block.
const MARKED: char = 'm';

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

impl Index {
    fn splice(&mut self, at: Range<usize>, blocks: &str, groups: &str) {
        let start = at.start;
        self.blocks.remove(at.clone());
        self.groups.remove(at);
        self.blocks.insert(start, blocks);
        self.groups.insert(start, groups);
    }

    // A join can form a closer in code or remove the last pipe in a row.
    fn retain_rows(&mut self, text: &Rope, old: Range<usize>, kind: char) -> bool {
        let end = text.len_lines() - (self.blocks.len_chars() - old.end);
        if !self.blocks.slice(old.clone()).chars().all(|c| c == kind) {
            return false;
        }
        let part = lines(text, old.start..end).to_string();
        let size = end - old.start;
        let same = match kind {
            BODY => !md::has_fence_marker(&part),
            _ => part.split('\n').take(size).all(md::continues_table),
        };
        if same && end != old.end {
            self.splice(old, &kind.to_string().repeat(size), &"\n".repeat(size));
        }
        same
    }

    // A split or join within one proven group shifts the suffix without
    // changing its breaks. Recheck new text before trusting either edge.
    fn retain(&mut self, text: &Rope, group: Range<usize>, marked: bool) -> bool {
        let end = text.len_lines() - (self.blocks.len_chars() - group.end);
        let size = end - group.start;
        // A deletion from a marked section can run through the opening
        // fence. Its old closer may now open a different code block.
        if size > 2 * GROUP || self.blocks.slice(group.clone()).chars().any(|c| c == FENCE) {
            return false;
        }
        let part = lines(text, group.start..end).to_string();
        let last = self.blocks.char(group.end - 1);
        let blank = part.split('\n').take(size).position(md::is_blank_line);
        if blank != (last == '\n').then_some(size - 1) {
            return false;
        }
        let spaces = || " ".repeat(size - 1);
        let marks = if marked {
            let Some(marks) = marked_breaks(&part, spaces()) else {
                return false;
            };
            marks
        } else if independent(&part) {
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
            self.splice(before, &marks, &marks.replace(MARKED, "\n"));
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
                FENCE | RULE => false,
                // A closing fence has its own group. Removing it can put every
                // following line in code even when the new line is blank.
                '\n' if group.len() == 1 => false,
                kind @ (BODY | ROW) => self.retain_rows(text, first..last + 1, kind),
                end => {
                    // Adding a pipe on the line after a table can extend it.
                    let prev = group.start.checked_sub(1).map(|i| self.blocks.char(i));
                    let begins = prev == Some(MARKED);
                    let marked = begins || end == MARKED;
                    if marked && last < block.end {
                        // Losing a marker can join the previous block. A
                        // deletion can also span the break before the next.
                        if begins && first == group.start {
                            group.start = around(&self.groups, first - 1).start;
                        }
                        group.end = around(&self.groups, last).end;
                    }
                    !matches!(prev, Some(RULE | ROW))
                        && last < group.end
                        && self.retain(text, group, marked)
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
            let source = part.to_string();
            let breaks = restarts(&source, next - start);
            if next == text.len_lines() || breaks.ends_with('\n') {
                let (blocks, groups) = groups(part, &source, &breaks);
                self.splice(start..end, &blocks, &groups);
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
            b'\\' | b'<' | b'>' => return false,
            b'`' | b'*' | b'_' | b'~' => markers += 1,
            _ => {}
        }
    }
    if md::has_fence_marker(source) || md::has_table_rule(source) {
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

// Inline formatting can cross continuation lines. Only split before
// explicit block markers, which a table or code fence could hide.
fn marked_breaks(source: &str, mut marks: String) -> Option<String> {
    if md::has_fence_marker(source) || md::has_table_rule(source) {
        return None;
    }
    for (i, raw) in source.split_terminator('\n').skip(1).enumerate() {
        if md::starts_marked_block(raw.strip_suffix('\r').unwrap_or(raw)) {
            marks.replace_range(i..i + 1, "m");
        }
    }
    Some(marks)
}

fn groups(text: RopeSlice<'_>, source: &str, breaks: &str) -> (String, String) {
    let mut blocks = breaks.to_owned();
    let mut marks = breaks.to_owned();
    let slice = |lo, hi| &source[text.line_to_byte(lo)..text.line_to_byte(hi)];
    let mut next = 0;
    for block in breaks.split_inclusive('\n') {
        let start = next;
        next += block.len();
        // The opener ends all inline spans, but must stay in the
        // same block as the preceding text in case it is edited.
        let block = block.split_once(FENCE).map_or(block, |(prose, _)| prose);
        if block.len() <= 2 * GROUP || block.contains(RULE) {
            continue;
        }
        let end = start + block.len();
        let part = slice(start, end);
        // One marker per full chunk bounds a section to less than two
        // chunks. These breaks survive unfinished emphasis while typing.
        let chunks = (start..end).step_by(GROUP);
        let chunk = |i| slice(i, (i + GROUP).min(end));
        let dense = chunks
            .clone()
            .take(block.len() / GROUP)
            .all(|i| chunk(i).lines().any(md::starts_marked_block));
        if !dense && chunks.clone().all(|i| independent(chunk(i))) {
            for line in chunks.skip(1) {
                marks.replace_range(line - 1..line, "\n");
            }
        } else if let Some(cuts) = marked_breaks(part, block.to_owned()) {
            blocks.replace_range(start..end, &cuts);
            marks.replace_range(start..end, &cuts);
        }
        if end < next {
            marks.replace_range(end - 1..end, "\n");
        }
    }
    let groups = marks.replace([FENCE, BODY, RULE, ROW, MARKED], "\n");
    (blocks, groups)
}

fn restarts(source: &str, count: usize) -> String {
    use md::SourceLine::*;
    md::source_lines(source)
        .take(count)
        .map(|line| match line {
            Text => ' ',
            Blank | CloseFence => '\n',
            OpenFence => FENCE,
            Code => BODY,
            TableRule => RULE,
            TableRow => ROW,
        })
        .collect()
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
        let line = crate::content(self.text.line(number));
        if line.len_chars() == 0 {
            return Vec::new();
        }
        let kind = self.index.blocks.char(number);
        if kind == BODY {
            return vec![Decoration {
                range: 0..line.len_utf16_cu(),
                rgba: CODE,
                ..Decoration::default()
            }];
        }
        if !self.lines.contains(&number) {
            self.lines = self.context(number);
            self.styled = if kind == ROW {
                md::style_table_row(&line.to_string())
            } else {
                style(&lines(&self.text, self.lines.clone()).to_string())
            };
        }
        let position = |n| self.text.char_to_utf16_cu(self.text.line_to_char(n));
        let start = position(number) - position(self.lines.start);
        let end = start + line.len_utf16_cu();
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
