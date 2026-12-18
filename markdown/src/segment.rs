//! Segments, embeds, and plain text.
//!
//! @ref LLP 1045 D4, D7 — a text segment is what one node paints; an image,
//! an embed and a table are the blocks text cannot be.

use std::borrow::Cow;

use crate::block::{Block, BlockKind};
use crate::inline::{angle_destination, decode_destination, titled_destination};
use crate::style::Replacement;

/// Who serves an embed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    /// YouTube.
    YouTube,
    /// X, formerly Twitter.
    X,
    /// Instagram.
    Instagram,
    /// TikTok.
    TikTok,
}

impl Provider {
    /// The provider's lowercase name, for a Contract `if`.
    pub fn name(self) -> &'static str {
        match self {
            Provider::YouTube => "youtube",
            Provider::X => "x",
            Provider::Instagram => "instagram",
            Provider::TikTok => "tiktok",
        }
    }
}

/// A URL recognized as embeddable content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Embed {
    /// Who serves it.
    pub provider: Provider,
    /// The provider's identifier for the content.
    pub id: String,
    /// The URL passed to [`embed`]. For angle-bracket figure destinations,
    /// Markdown escapes have already been decoded.
    ///
    /// ```
    /// use exact_markdown::{segments, Segment};
    /// let parts = segments(r"[Watch](<https://youtu.be/abc\_123>)", 0);
    /// let Segment::Embed { embed, .. } = &parts[0] else {
    ///     panic!("expected an embed");
    /// };
    /// assert_eq!(embed.url, "https://youtu.be/abc_123");
    /// ```
    pub url: String,
    /// What an `iframe` loads; empty when the identifier cannot be framed.
    pub frame: String,
    /// A poster image derivable without a request; empty when there is none.
    pub poster: String,
}

/// One piece of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment<'a> {
    /// Markdown a single `markup` node paints.
    Text(&'a str),
    /// A lone image: `![Caption](src)`.
    Image {
        /// The caption, drawn beneath and read as the accessible name.
        caption: &'a str,
        /// The image's source.
        src: Cow<'a, str>,
    },
    /// A lone video file: `![Caption](clip.mp4)`.
    Video {
        /// The caption.
        caption: &'a str,
        /// The video's source.
        src: Cow<'a, str>,
    },
    /// A lone embeddable URL, bare or as `[Caption](url)`.
    Embed {
        /// The caption; empty for a bare URL.
        caption: &'a str,
        /// The content.
        embed: Embed,
    },
    /// A pipe table: rows of cells, each cell inline Markdown.
    Table {
        /// The rows; the first is the header.
        rows: Vec<Vec<&'a str>>,
    },
    /// A fenced code block split out by [`segments_with_fences`].
    Fence {
        /// The fence info string (language tag).
        lang: &'a str,
        /// The fenced body text.
        body: &'a str,
        /// Whether a matching closing fence has arrived in the stream.
        closed: bool,
    },
    /// An embedded streamed widget fence (`widget`, `x3wd`, `exact-widget`, `exact-chart`,
    /// `exact-math`, or `exact-diagram`), split mid-stream from surrounding prose.
    Widget {
        /// The widget fence tag (`x3wd`, `exact-widget`, `exact-chart`, etc.).
        kind: &'a str,
        /// The streamed widget body (partial JSONL or descriptor lines when `closed == false`).
        body: &'a str,
        /// Whether the closing fence has arrived.
        closed: bool,
    },
}

/// What a paragraph that is one figure says: (caption, target, image syntax).
/// `![Caption](src)`, `[Caption](url)`, a bare URL, or one in angle brackets.
pub(crate) fn figure(text: &str) -> Option<(&str, Cow<'_, str>, bool)> {
    let t = text.trim();
    let url = |t: &str| {
        (t.starts_with("https://") || t.starts_with("http://")) && !t.contains(char::is_whitespace)
    };
    if let Some(inner) = t.strip_prefix('<').and_then(|t| t.strip_suffix('>')) {
        return url(inner).then_some(("", Cow::Borrowed(inner), false));
    }
    if url(t) {
        return Some(("", Cow::Borrowed(t), false));
    }
    let image = t.starts_with('!');
    let body = t.strip_prefix('!').unwrap_or(t);
    let body = body.strip_prefix('[')?;
    let at = body.find("](")?;
    let (caption, target) = (&body[..at], &body[at + 2..]);
    if caption.contains(['[', ']', '\n']) {
        return None;
    }
    let target = target.trim_start_matches([' ', '\t', '\n', '\r']);
    if !target.ends_with(')') {
        return None;
    }
    let cs: Vec<_> = target.char_indices().collect();
    let target = if target.starts_with('<') {
        let (close, range) = angle_destination(&cs, 0, cs.len())?;
        if close + 1 != cs.len() {
            return None;
        }
        decode_destination(&target[range])
    } else {
        let target = match titled_destination(&cs, 0, cs.len()) {
            Some((close, _)) if close + 1 != cs.len() => return None,
            Some((_, range)) => &target[range],
            None => target.strip_suffix(')')?,
        };
        if target.contains([')', '(']) {
            return None;
        }
        decode_destination(target.split_whitespace().next().unwrap_or(""))
    };
    if !image
        && (target.is_empty()
            || target.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')')))
    {
        return None;
    }
    Some((caption.trim(), target, image))
}

/// Whether a figure's target is a video file.
pub fn video(target: &str) -> bool {
    let path = target.split(['?', '#']).next().unwrap_or("");
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "mp4" | "mov" | "m4v" | "webm"
        )
    })
}

/// What a lone figure paragraph is: an embed, a video, or an image.
pub(crate) fn kind(text: &str) -> Option<BlockKind> {
    let (_, target, image) = figure(text)?;
    if !image && embed(&target).is_some() {
        Some(BlockKind::Embed)
    } else if image && video(&target) {
        Some(BlockKind::Video)
    } else if image {
        Some(BlockKind::Image)
    } else {
        None
    }
}

fn identifier(s: &str) -> Option<&str> {
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(s.len());
    (end > 0).then(|| &s[..end])
}

/// Recognizes a YouTube, X, Instagram or TikTok URL.
pub fn embed(url: &str) -> Option<Embed> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    let host = ["www.", "m.", "mobile."]
        .iter()
        .find_map(|p| host.strip_prefix(p))
        .unwrap_or(&host);
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let query = query.split('#').next().unwrap_or("");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let made = |provider, id: &str, frame: String, poster: String| {
        Some(Embed {
            provider,
            id: id.to_string(),
            url: url.to_string(),
            frame,
            poster,
        })
    };
    match host {
        "youtube.com" | "youtube-nocookie.com" | "youtu.be" => {
            let id = match (host, parts.as_slice()) {
                ("youtu.be", [id, ..]) => identifier(id),
                (_, ["watch"]) => query
                    .split('&')
                    .find_map(|p| p.strip_prefix("v="))
                    .and_then(identifier),
                (_, ["shorts" | "embed" | "live", id, ..]) => identifier(id),
                _ => None,
            }?;
            // A start time is the one playback parameter worth carrying.
            let start = query
                .split('&')
                .find_map(|p| p.strip_prefix("t=").or_else(|| p.strip_prefix("start=")))
                .map(|t| t.trim_end_matches('s'))
                .filter(|t| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()))
                .map(|t| format!("?start={t}"))
                .unwrap_or_default();
            made(
                Provider::YouTube,
                id,
                format!("https://www.youtube-nocookie.com/embed/{id}{start}"),
                format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
            )
        }
        "twitter.com" | "x.com" => match parts.as_slice() {
            [_, "status", id, ..] if id.bytes().all(|c| c.is_ascii_digit()) && !id.is_empty() => {
                made(
                    Provider::X,
                    id,
                    format!("https://platform.twitter.com/embed/Tweet.html?id={id}"),
                    String::new(),
                )
            }
            _ => None,
        },
        "instagram.com" => match parts.as_slice() {
            [kind @ ("p" | "reel" | "tv"), id, ..] => {
                let id = identifier(id)?;
                made(
                    Provider::Instagram,
                    id,
                    format!("https://www.instagram.com/{kind}/{id}/embed"),
                    String::new(),
                )
            }
            _ => None,
        },
        "tiktok.com" => match parts.as_slice() {
            [user, "video", id, ..]
                if user.starts_with('@')
                    && !id.is_empty()
                    && id.bytes().all(|c| c.is_ascii_digit()) =>
            {
                made(
                    Provider::TikTok,
                    id,
                    format!("https://www.tiktok.com/player/v1/{id}"),
                    String::new(),
                )
            }
            _ => None,
        },
        // A short link names the content only after a redirect.
        "vm.tiktok.com" | "vt.tiktok.com" => made(
            Provider::TikTok,
            identifier(parts.first()?)?,
            String::new(),
            String::new(),
        ),
        _ => None,
    }
}

// Skip the alignment row. The remaining cells borrow their original source.
pub(crate) fn table_rows<'a, 'b>(
    source: &'a str,
    block: &'b Block,
) -> impl Iterator<Item = Vec<&'a str>> + use<'a, 'b> {
    block
        .content
        .iter()
        .enumerate()
        .filter(|(n, _)| *n != 1)
        .map(move |(_, r)| cells(&source[r.clone()]))
}

fn cells(line: &str) -> Vec<&str> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t
        .strip_suffix('|')
        .filter(|s| !s.ends_with('\\'))
        .unwrap_or(t);
    let (mut out, mut start, mut escaped) = (Vec::new(), 0, false);
    for (i, c) in t.char_indices() {
        if c == '|' && !escaped {
            out.push(t[start..i].trim());
            start = i + 1;
        }
        escaped = c == '\\' && !escaped;
    }
    out.push(t[start..].trim());
    out
}

fn is_widget_fence_lang(lang: &str) -> bool {
    let token = lang.split_whitespace().next().unwrap_or("");
    matches!(
        token.to_ascii_lowercase().as_str(),
        "widget" | "x3wd" | "exact-widget" | "exact-chart" | "exact-math" | "exact-diagram"
    )
}

/// Cuts `source` at block boundaries. Images, embeds, tables, and streamed widget fences
/// are their own segments; text between them is one segment, or several of at most `limit`
/// bytes where a block boundary allows it (zero is no limit).
pub fn segments<'a>(source: &'a str, limit: usize) -> Vec<Segment<'a>> {
    segments_inner::<false>(source, limit, false)
}

/// Like [`segments`], and also splits non-widget fenced code blocks into [`Segment::Fence`].
pub fn segments_with_fences<'a>(source: &'a str, limit: usize) -> Vec<Segment<'a>> {
    segments_inner::<false>(source, limit, true)
}

/// Split out only tables. Figures and fences stay in the surrounding Markdown
/// so a text reader can render their captions, code and paragraph breaks.
pub fn table_segments(source: &str) -> Vec<Segment<'_>> {
    segments_inner::<true>(source, 0, false)
}

// Specialize the web reader so it need not link the figure and widget exporters.
fn segments_inner<'a, const TABLES_ONLY: bool>(
    source: &'a str,
    limit: usize,
    split_fences: bool,
) -> Vec<Segment<'a>> {
    let blocks = crate::block::scan(source);
    let mut out = Vec::new();
    let mut text: Option<std::ops::Range<usize>> = None;
    let flush = |text: &mut Option<std::ops::Range<usize>>, out: &mut Vec<Segment<'a>>| {
        if let Some(range) = text.take() {
            out.push(Segment::Text(&source[range]));
        }
    };
    let mut idx = 0usize;
    while idx < blocks.len() {
        let block = &blocks[idx];
        if !TABLES_ONLY && block.kind == BlockKind::Fence && block.group.start == block.range.start
        {
            let open_line = &source[block.range.clone()];
            let info = open_line
                .trim_start_matches(' ')
                .trim_start_matches(['`', '~'])
                .trim();
            let widget = is_widget_fence_lang(info);
            if widget || split_fences {
                flush(&mut text, &mut out);
                let mut body: &'a str = "";
                let mut closed = false;
                let mut j = idx + 1;
                while j < blocks.len() && blocks[j].group == block.group {
                    match blocks[j].kind {
                        BlockKind::Code => body = &source[blocks[j].range.clone()],
                        BlockKind::Fence => closed = true,
                        _ => {}
                    }
                    j += 1;
                }
                if widget {
                    out.push(Segment::Widget {
                        kind: info.split_whitespace().next().unwrap_or(info),
                        body,
                        closed,
                    });
                } else {
                    out.push(Segment::Fence {
                        lang: info,
                        body,
                        closed,
                    });
                }
                idx = j;
                continue;
            }
        }
        let line = block.content.first().map(|r| source[r.clone()].trim());
        let alone = match (&block.kind, line) {
            (BlockKind::Table, _) => Some(Segment::Table {
                rows: table_rows(source, block).collect(),
            }),
            _ if TABLES_ONLY => None,
            (BlockKind::Embed, Some(line)) => figure(line).and_then(|(caption, target, _)| {
                embed(&target).map(|embed| Segment::Embed { caption, embed })
            }),
            (BlockKind::Video, Some(line)) => {
                figure(line).map(|(caption, src, _)| Segment::Video { caption, src })
            }
            (BlockKind::Image, Some(line)) => {
                figure(line).map(|(caption, src, _)| Segment::Image { caption, src })
            }
            _ => None,
        };
        if let Some(segment) = alone {
            flush(&mut text, &mut out);
            out.push(segment);
            idx += 1;
            continue;
        }
        // A fenced block is never cut: only its opening fence may start a segment.
        let inside = matches!(block.kind, BlockKind::Code)
            || (block.kind == BlockKind::Fence && block.group.start != block.range.start);
        match &mut text {
            Some(range) if inside || limit == 0 || block.range.end - range.start <= limit => {
                range.end = block.range.end
            }
            _ => {
                flush(&mut text, &mut out);
                text = Some(block.range.clone());
            }
        }
        idx += 1;
    }
    flush(&mut text, &mut out);
    out
}

/// The text a reader sees: markers gone, bullets and boxes as glyphs.
pub fn plain(source: &str) -> String {
    plain_with(source, &crate::Atoms::default())
}

/// The plain text of `range` (UTF-16) of `source`, each atom its label (⌘⇧C
/// of a selection, LLP 1045.000 D5). The whole source decides what is
/// syntax: a selection inside a code block keeps its `*` and `_`, and one
/// that ends inside `**bold**` loses the closing `**`.
pub fn plain_range(source: &str, range: crate::Range, atoms: &crate::Atoms) -> String {
    let offsets = crate::offsets::Offsets::new(source);
    let a = offsets.to8(range.start.min(range.end));
    let b = offsets.to8(range.start.max(range.end));
    plain_in(source, a..b, atoms)
}

/// The plain text with each atom as its label (⌘⇧C, LLP 1045.000 D5).
pub fn plain_with(source: &str, atoms: &crate::Atoms) -> String {
    plain_in(source, 0..source.len(), atoms)
}

/// The plain text of the bytes `within` of `source`. A marker, atom or glyph
/// the range takes only part of is still what the reader sees there: its
/// replacement, or nothing.
fn plain_in(source: &str, within: std::ops::Range<usize>, atoms: &crate::Atoms) -> String {
    let analysis = crate::style::analyze_with(source, None, atoms);
    let labels: Vec<String> = analysis
        .atoms
        .iter()
        .map(|a| {
            atoms
                .face(&source[a.range.clone()])
                .map(|f| f.label.as_str())
                .filter(|l| !l.is_empty())
                .unwrap_or(&a.default)
                .to_string()
        })
        .collect();
    let mut skips: Vec<(std::ops::Range<usize>, &str)> =
        analysis.hidden.iter().map(|r| (r.clone(), "")).collect();
    skips.extend(
        analysis
            .atoms
            .iter()
            .zip(&labels)
            .map(|(a, l)| (a.range.clone(), l.as_str())),
    );
    skips.extend(analysis.replaced.iter().map(|(r, with)| {
        (
            r.clone(),
            match with {
                Replacement::Bullet => "•",
                Replacement::TaskBox(true) => "☑",
                Replacement::TaskBox(false) => "☐",
                Replacement::Rule | Replacement::Footnote(_) => "",
            },
        )
    }));
    // A fence line goes with its line ending, so code does not gain blank lines.
    for block in analysis
        .blocks
        .iter()
        .filter(|b| b.kind == BlockKind::Fence)
    {
        let after = &source[block.range.end..];
        let eol = if after.starts_with("\r\n") {
            2
        } else if after.starts_with('\n') {
            1
        } else {
            0
        };
        let end = block.range.end + eol;
        skips.push((block.range.start..end, ""));
    }
    skips.sort_by_key(|s| (s.0.start, s.0.end));
    // The walk is the whole source's, so a skip inside another is passed over
    // as it is for the whole; only what it writes is kept to `within`.
    let clamp = |x: usize| x.clamp(within.start, within.end);
    let mut out = String::with_capacity(within.len());
    let mut at = 0;
    for (range, with) in skips {
        if range.start < at {
            at = at.max(range.end);
            continue;
        }
        out.push_str(&source[clamp(at)..clamp(range.start)]);
        if range.start < within.end && within.start < range.end {
            out.push_str(with);
        }
        at = range.end;
    }
    out.push_str(&source[clamp(at)..within.end]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_segments_keep_other_blocks_in_their_source_context() {
        let intro = "![chart](plot.png)\n\nA paragraph";
        let table = "| A | B |\n| - | - |\n| 1 | 2 |";
        let end = "```widget\n| x | y |\n| - | - |\n```\n\n![clip](file.mp4)";
        let source = format!("{intro}\n\n{table}\n\n{end}");
        assert_eq!(
            table_segments(&source),
            [
                Segment::Text(intro),
                Segment::Table {
                    rows: vec![vec!["A", "B"], vec!["1", "2"]]
                },
                Segment::Text(end),
            ]
        );
    }

    #[test]
    fn standalone_figure_and_inline_image_decode_escaped_destination_identically() {
        let src = "![a](img\\_1.png \"smile :)\")";
        let segs = segments(src, 1024);
        let fig_src = segs.iter().find_map(|s| match s {
            Segment::Image { src, .. } => Some(src.as_ref()),
            _ => None,
        });
        assert_eq!(fig_src, Some("img_1.png"));
        let inline_target = crate::style(src, None)
            .spans
            .into_iter()
            .find_map(|s| (!s.href.is_empty()).then_some(s.href));
        assert_eq!(inline_target.as_deref(), Some("img_1.png"));
    }
}
