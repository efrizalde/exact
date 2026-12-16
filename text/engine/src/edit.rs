//! Paragraph-owned artifacts and UTF-8 edit receipts (LLP 1186 E9).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{
    bidi,
    items::{ItemKind, Items},
    linebreak::BreakState,
    lines::{BalancePolicy, Exclusions, Line, Prepared, Settings},
    shaping,
};
mod source;
use core::{ops::Range, task::Poll};
use exact_layout::*;
use exact_text_tables::{bidi_class, script, BidiClass, Script as UcdScript};
use source::StyledSource;

#[derive(Clone, Debug)]
pub struct EditReceipt {
    pub range: Range<usize>,
    pub new_text: String,
    pub epoch: Epoch,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReflowMetrics {
    /// Retained scalars included in preparation windows, counting lookahead and repeated windows.
    pub existing_cp_in_windows: usize,
    /// New scalars included in preparation windows.
    pub new_cp_in_windows: usize,
    pub runs_reshaped: usize,
    pub existing_lines_revisited: usize,
    pub new_lines_emitted: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    StaleEpoch,
    InvalidRange,
    Layout(LayoutRefusal),
}
#[derive(Clone, Debug)]
struct Restart {
    bidi: bidi::Checkpoint,
    breaker: BreakState,
    after_lookahead: BreakState,
    next_script: UcdScript,
    next_level: Option<u8>,
    previous_level: Option<u8>,
    boxes: Vec<(NodeKey, Direction, VerticalAlign, usize, bool)>,
}
impl Restart {
    fn compatible(&self, r: &Self) -> bool {
        self.bidi.compatible(&r.bidi)
            && self.breaker == r.breaker
            && self.after_lookahead == r.after_lookahead
            && self.next_script == r.next_script
            && self.next_level == r.next_level
            && self.previous_level == r.previous_level
            && self.boxes == r.boxes
    }
}
/// A strong successor commits the script tail and resolves intervening spaces.
/// The retained bidi checkpoint must precede those spaces with every nested stack closed.
fn restart(p: &Prepared, byte: usize) -> Option<Restart> {
    if byte == 0 || byte >= p.flow.text.len() || p.styles[0].unicode_bidi != UnicodeBidi::Normal {
        return None;
    }
    let i = p.flow.index(byte);
    let next = p.flow.cells[i].ch();
    if !matches!(
        bidi_class(next),
        BidiClass::R | BidiClass::L | BidiClass::AL
    ) || matches!(script(next), UcdScript::Common | UcdScript::Inherited)
    {
        return None;
    }
    let edit = p.edit.as_ref()?;
    let cps = &edit.checkpoints;
    let cp = cps.get(cps.partition_point(|c| c.byte <= byte).checked_sub(1)?)?;
    if !p.flow.text[cp.byte..byte].chars().all(|c| c == ' ') {
        return None;
    }
    let j = p.runs.partition_point(|r| r.run.bytes.end <= byte);
    if !p.runs[j].safe_at(byte) || byte > p.itemization.committed_through {
        return None;
    }
    let b = p.breaks.binary_search_by_key(&byte, |b| b.byte()).ok()?;
    let stack = |mut current: Option<usize>| {
        let mut stack = vec![];
        while let Some(j) = current {
            stack.push(j);
            current = p.itemization.boxes[j].parent
        }
        stack.reverse();
        stack
    };
    let boxes = stack(p.itemization.context(i - 1))
        .into_iter()
        .zip(stack(p.itemization.context(i)))
        .take_while(|(a, b)| a == b)
        .map(|(j, _)| {
            let b = &p.itemization.boxes[j];
            (b.node, b.direction, b.align, b.style, b.culled)
        })
        .collect();
    let (breaker, after_lookahead) = edit.break_states[b];
    Some(Restart {
        boxes,
        bidi: cp.clone(),
        after_lookahead,
        breaker,
        next_script: script(next),
        previous_level: p.bidi.level(i - 1),
        next_level: p.bidi.level(i),
    })
}
#[derive(Clone)]
struct EditEdge {
    source: Range<u32>,
    expanded: Range<u32>,
}
fn edit_edges(p: &Prepared) -> Vec<EditEdge> {
    let flow = &p.flow;
    let mut edges = Vec::with_capacity(flow.cells.len());
    let clusters = &p.edit.as_ref().expect("editable paragraph").cluster_starts;
    for &end in clusters.iter().skip(1) {
        let start = edges.len();
        let end = flow.index(end as usize);
        let expanded = flow.source_start(start) as u32..flow.source_end(end - 1) as u32;
        for i in start..end {
            edges.push(EditEdge {
                source: flow.source_start(i) as u32..flow.source_end(i) as u32,
                expanded: expanded.clone(),
            });
        }
    }
    let letter = |i: usize| {
        let ch = flow.cells[i].ch();
        matches!(
            bidi_class(ch),
            BidiClass::AL | BidiClass::R | BidiClass::NSM
        ) || ch == '\u{200d}'
    };
    // A joining span can cross a line. Resolve both ends before splitting the window.
    for r in p.runs.iter().filter(|r| shaping::joining_run(&r.run)) {
        let mut i = flow.index(r.run.bytes.start);
        let end = flow.index(r.run.bytes.end);
        while i < end {
            if !letter(i) {
                i += 1;
                continue;
            }
            let start = i;
            i += 1;
            while i < end && letter(i) {
                i += 1;
            }
            let span = edges[start].expanded.start..edges[i - 1].expanded.end;
            for edge in &mut edges[start..i] {
                edge.expanded = span.clone();
            }
        }
    }
    edges
}
struct CachedLine {
    base: usize,
    edges: Box<[EditEdge]>,
    restart: Option<Restart>,
}
impl CachedLine {
    fn new(
        p: &Prepared,
        edges: &[EditEdge],
        local: Range<usize>,
        restart: Option<Restart>,
    ) -> Self {
        let start = p.flow.index(local.start);
        let end = p.flow.index(local.end);
        Self {
            base: p.flow.source_start(start),
            // An insertion at a wrap also touches the preceding cell.
            edges: edges[start.saturating_sub(1)..end].into(),
            restart,
        }
    }
}
fn cache_lines(p: &Prepared, lines: &[Line]) -> Vec<CachedLine> {
    let edges = edit_edges(p);
    lines
        .iter()
        .map(|l| CachedLine::new(p, &edges, l.bytes.clone(), restart(p, l.bytes.start)))
        .collect()
}
pub struct ParagraphState {
    text: String,
    styles: Vec<TextStyle>,
    styled: Option<StyledSource>,
    settings: Settings,
    epoch: Epoch,
    lines: Vec<Line>,
    cache: Vec<CachedLine>,
    had_exclusions: bool,
    environment: Option<EnvRevision>,
    balance: Option<BalancePolicy>,
}
fn shifted(n: usize, delta: isize) -> usize {
    n.checked_add_signed(delta)
        .expect("mapped paragraph offset")
}
fn shift_range(r: &mut Range<usize>, by: isize) {
    r.start = shifted(r.start, by);
    r.end = shifted(r.end, by)
}
fn place(l: &mut Line, source: isize, flat: isize, block: LayoutUnit) {
    shift_range(&mut l.source, source);
    if let Some((extent, _)) = &mut l.selection_extension {
        shift_range(&mut extent.source, source);
    }
    shift_range(&mut l.bytes, flat);
    l.block = l.block.add(block);
    l.discretionary = l.discretionary.map(|byte| shifted(byte, flat));
    for item in &mut l.text_ranges {
        item.byte = shifted(item.byte, flat);
        shift_range(&mut item.range.source, source);
    }
    for atom in &mut l.atomics {
        shift_range(&mut atom.source, source)
    }
    for g in &mut l.glyphs {
        shift_range(&mut g.source, source);
        g.glyph.cluster = shifted(g.glyph.cluster as usize, flat).try_into().unwrap()
    }
}
impl ParagraphState {
    pub fn new(
        text: String,
        style: TextStyle,
        settings: Settings,
        epoch: Epoch,
        shaper: &mut dyn Shaper,
        exclusions: Option<&Exclusions<'_>>,
    ) -> Result<Self, LayoutRefusal> {
        let items = Items::plain(&text);
        Self::build(
            text,
            &items,
            vec![style],
            settings,
            epoch,
            shaper,
            exclusions,
        )
    }
    pub fn with_items(
        source: String,
        items: &Items,
        styles: Vec<TextStyle>,
        settings: Settings,
        epoch: Epoch,
        shaper: &mut dyn Shaper,
        exclusions: Option<&Exclusions<'_>>,
    ) -> Result<Self, LayoutRefusal> {
        let styled = StyledSource::new(&source, items);
        let mut state = Self::build(source, items, styles, settings, epoch, shaper, exclusions)?;
        state.styled = Some(styled);
        Ok(state)
    }
    fn build(
        text: String,
        items: &Items,
        styles: Vec<TextStyle>,
        settings: Settings,
        epoch: Epoch,
        shaper: &mut dyn Shaper,
        exclusions: Option<&Exclusions<'_>>,
    ) -> Result<Self, LayoutRefusal> {
        let p = Prepared::new_editable(items, &styles, settings, shaper)?;
        let lines = p.layout(shaper, exclusions);
        let cache = cache_lines(&p, &lines);
        Ok(Self {
            text,
            styles,
            styled: None,
            settings: p.settings.clone(),
            epoch,
            lines,
            cache,
            had_exclusions: exclusions.is_some(),
            environment: None,
            balance: None,
        })
    }
    /// Install the linked selection policy when resolving a balanced paragraph.
    pub fn set_balance(
        &mut self,
        policy: BalancePolicy,
        shaper: &mut dyn Shaper,
    ) -> Result<(), LayoutRefusal> {
        if self.styles[0].text_wrap == TextWrap::Balance && !self.had_exclusions {
            let mut items = Items::default();
            if let Some(styled) = &self.styled {
                styled.window(&mut items, &self.text, 0..self.text.len())
            } else {
                items.push_text(&self.text, 0, 0)
            }
            let p = Prepared::prepare_editable(
                &items,
                &self.styles,
                self.settings.clone(),
                shaper,
                None,
            )?;
            self.lines = p.balanced(shaper, policy);
            self.cache = cache_lines(&p, &self.lines);
        }
        self.balance = Some(policy);
        Ok(())
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }
    fn expanded_edge(&self, byte: usize, left: bool) -> usize {
        let line = self
            .lines
            .partition_point(|l| l.source.end <= byte)
            .min(self.lines.len().saturating_sub(1));
        let Some(c) = self.cache.get(line) else {
            return byte;
        };
        let l = &self.lines[line];
        let local = byte.saturating_sub(l.source.start) + c.base;
        let after = c.edges.partition_point(|e| e.source.end as usize <= local);
        let mut i = after.min(c.edges.len() - 1);
        if left
            && after > 0
            && (after == c.edges.len() || c.edges[i].source.start as usize == local)
        {
            i = after - 1;
        }
        let edge = &c.edges[i].expanded;
        let offset = if left { edge.start } else { edge.end };
        shifted(l.source.start, offset as isize - c.base as isize)
    }
    pub fn apply(
        &mut self,
        edit: EditReceipt,
        shaper: &mut dyn Shaper,
        exclusions: Option<&Exclusions<'_>>,
    ) -> Result<ReflowMetrics, EditError> {
        self.apply_in_environment(edit, shaper, exclusions, None)
    }
    /// Equal revisions certify that the exclusion function describes the same geometry.
    pub fn apply_in_environment(
        &mut self,
        edit: EditReceipt,
        shaper: &mut dyn Shaper,
        exclusions: Option<&Exclusions<'_>>,
        revision: Option<EnvRevision>,
    ) -> Result<ReflowMetrics, EditError> {
        self.apply_located(edit, shaper, exclusions, revision, |_, _| {})
    }

    /// Report the UTF-8 source range in the edited document before preparing
    /// each window, including retries. The range precedes whitespace processing.
    /// Only a host with a one-to-one source mapping may add its start directly
    /// to a fallback target. The edit-local fallback contract still applies.
    pub fn apply_located<S: Shaper + ?Sized>(
        &mut self,
        edit: EditReceipt,
        shaper: &mut S,
        exclusions: Option<&Exclusions<'_>>,
        revision: Option<EnvRevision>,
        mut locate: impl FnMut(&mut S, Range<usize>),
    ) -> Result<ReflowMetrics, EditError> {
        let geometry_changed = self.had_exclusions != exclusions.is_some()
            || exclusions.is_some() && (self.environment.is_none() || self.environment != revision);
        let balance = self
            .balance
            .filter(|_| self.styles[0].text_wrap == TextWrap::Balance && exclusions.is_none());
        if edit.epoch <= self.epoch {
            return Err(EditError::StaleEpoch);
        }
        if self.text.get(edit.range.clone()).is_none() {
            return Err(EditError::InvalidRange);
        }
        // A host may select any target's face from the whole flattened paragraph.
        // Small windows can also refuse the edit, so prepare those before changing the source.
        let staged = !shaper.fallback_is_edit_local() || shaper.fallback_window_limit() < 4;
        let rebuild = staged || geometry_changed || balance.is_some();
        let mut metrics = ReflowMetrics::default();
        let n = self.lines.len();
        let touched = self
            .expanded_edge(edit.range.start, true)
            .min(edit.range.start);
        let dirty_end = self
            .expanded_edge(edit.range.end, false)
            .max(edit.range.end);
        let changed = self
            .lines
            .partition_point(|l| l.source.end <= touched)
            .min(n.saturating_sub(1));
        let mut begin = changed.saturating_sub(1);
        if rebuild || self.styles[0].unicode_bidi == UnicodeBidi::Plaintext {
            begin = 0
        }
        while begin > 0 && self.cache[begin].restart.is_none() {
            begin -= 1
        }
        let source = if begin == 0 {
            0
        } else {
            self.lines[begin].source.start
        };
        let flat = if begin == 0 {
            0
        } else {
            self.lines[begin].bytes.start
        };
        let block = if begin == 0 {
            LayoutUnit::ZERO
        } else {
            self.lines[begin].block
        };
        let seed = self.cache.get(begin).and_then(|c| c.restart.clone());
        let delta = edit.new_text.len() as isize - edit.range.len() as isize;
        let mut next = staged.then(|| (self.text.clone(), self.styled.clone()));
        let (text, styled) = match &mut next {
            Some((text, styled)) => (text, styled),
            None => (&mut self.text, &mut self.styled),
        };
        if let Some(rich) = styled {
            rich.apply(&edit)
        }
        text.replace_range(edit.range.clone(), &edit.new_text);
        let new_end = edit.range.start + edit.new_text.len();
        let suffix = self.lines.partition_point(|l| l.source.start <= dirty_end);
        let mut window = if rebuild { n } else { (suffix + 3).min(n) };
        // Charge partial attempts at most one pass over the edited tail.
        let mut remaining = text.len() - source;
        loop {
            while window < n
                && (self.cache[window].restart.is_none()
                    || self.styles[0].unicode_bidi == UnicodeBidi::Plaintext)
            {
                window += 1
            }
            let mut limit = if window == n {
                text.len()
            } else {
                shifted(self.lines[window].source.start, delta)
            };
            if limit - source > remaining {
                window = n;
                limit = text.len();
            }
            let slice = &text[source..limit];
            locate(shaper, source..limit);
            metrics.existing_cp_in_windows += text[source..edit.range.start].chars().count()
                + text[new_end..limit].chars().count();
            metrics.new_cp_in_windows += edit.new_text.chars().count();
            let mut counted = CountShapes {
                inner: shaper,
                calls: 0,
            };
            let items = if let Some(styled) = &styled {
                let mut items = Items::default();
                if let Some(s) = &seed {
                    for &(node, direction, vertical_align, style, culled) in &s.boxes {
                        items.push(
                            ItemKind::InlineBoxStart {
                                node,
                                direction,
                                continuation: true,
                                padding_start: LayoutUnit::ZERO,
                                border_start: LayoutUnit::ZERO,
                                margin_start: LayoutUnit::ZERO,
                                vertical_align,
                                paint_only: culled,
                            },
                            0..0,
                            style,
                        );
                    }
                }
                styled.window(&mut items, text, source..limit);
                items
            } else {
                Items::plain(slice)
            };
            let p = Prepared::prepare_editable(
                &items,
                &self.styles,
                self.settings.clone(),
                &mut counted,
                seed.as_ref().map(|s| (&s.bidi, s.breaker)),
            )
            .map_err(EditError::Layout)?;
            let edges = edit_edges(&p);
            let mut job = p.synchronous_job();
            job.block = block;
            job.continuation = begin > 0;
            let mut chosen = balance.map(|policy| p.balanced(&mut counted, policy).into_iter());
            let mut next_lines = vec![];
            let mut next_cache = vec![];
            let mut convergence = None;
            loop {
                let line = if let Some(lines) = &mut chosen {
                    let Some(line) = lines.next() else { break };
                    line
                } else {
                    match job.next(&p, &mut counted, exclusions, &mut Budget::new(u32::MAX)) {
                        Poll::Ready(Some(l)) => l,
                        Poll::Ready(None) => break,
                        Poll::Pending => continue,
                    }
                };
                let local = line.bytes.clone();
                let end = local.end;
                let mut line = line;
                place(&mut line, source as isize, flat as isize, LayoutUnit::ZERO);
                if line.source.start < edit.range.start || line.source.start >= new_end {
                    metrics.existing_lines_revisited += 1
                } else {
                    metrics.new_lines_emitted += 1
                }
                let state = if local.start == 0 {
                    seed.clone()
                } else {
                    restart(&p, local.start)
                };
                next_cache.push(CachedLine::new(&p, &edges, local, state));
                let source_end = line.source.end;
                let flat_end = line.bytes.end;
                next_lines.push(line);
                if source_end < shifted(dirty_end, delta) || source_end == limit || rebuild {
                    continue;
                }
                let old_end = shifted(source_end, -delta);
                let Ok(j) = self
                    .lines
                    .binary_search_by_key(&old_end, |l| l.source.start)
                else {
                    continue;
                };
                if j <= begin || j >= window {
                    continue;
                }
                let Some(old) = &self.cache[j].restart else {
                    continue;
                };
                if restart(&p, end).is_some_and(|s| s.compatible(old))
                    && (exclusions.is_none() || self.lines[j].block == job.block)
                {
                    convergence = Some((
                        j,
                        flat_end as isize - self.lines[j].bytes.start as isize,
                        job.block.sub(self.lines[j].block),
                    ));
                    break;
                }
            }
            metrics.runs_reshaped += counted.calls;
            if window < n && convergence.is_none() {
                // Old line counts miss newly pasted text. At least quadruple
                // the byte span, rounding up to a certified line boundary.
                remaining -= slice.len();
                let extra = slice.len().saturating_mul(3);
                let minimum = self.lines[window].source.start.saturating_add(extra);
                window += 1;
                window += self.lines[window..].partition_point(|l| l.source.start < minimum);
                continue;
            }
            let stop = if let Some((j, flat_delta, block_delta)) = convergence {
                for l in &mut self.lines[j..] {
                    place(l, delta, flat_delta, block_delta)
                }
                j
            } else {
                n
            };
            self.lines.splice(begin..stop, next_lines);
            self.cache.splice(begin..stop, next_cache);
            break;
        }
        if let Some((text, styled)) = next {
            self.text = text;
            self.styled = styled;
        }
        self.environment = revision;
        self.epoch = edit.epoch;
        self.had_exclusions = exclusions.is_some();
        Ok(metrics)
    }
}
struct CountShapes<'a, S: ?Sized> {
    inner: &'a mut S,
    calls: usize,
}
impl<S: Shaper + ?Sized> Shaper for CountShapes<'_, S> {
    fn shape(&mut self, req: &ShapeRequest<'_>) -> ShapedRun {
        self.calls += 1;
        self.inner.shape(req)
    }
    fn metrics(&mut self, f: FontId) -> FontMetrics {
        self.inner.metrics(f)
    }
    fn fallback(&mut self, s: &str, f: &FontStyle, l: Lang) -> Vec<(Range<usize>, FontId)> {
        self.inner.fallback(s, f, l)
    }
    fn fallback_is_edit_local(&self) -> bool {
        self.inner.fallback_is_edit_local()
    }
    fn fallback_window_limit(&self) -> usize {
        self.inner.fallback_window_limit()
    }
    fn fallback_window(
        &mut self,
        paragraph: &str,
        target: Range<usize>,
        font: &FontStyle,
        lang: Lang,
    ) -> Vec<(Range<usize>, FontId)> {
        self.inner.fallback_window(paragraph, target, font, lang)
    }
    fn word_boundaries(&mut self, s: &str, l: Lang) -> Option<Segmentation> {
        self.inner.word_boundaries(s, l)
    }
    fn capabilities(&self) -> ShaperCapabilities {
        self.inner.capabilities()
    }
}

#[test]
fn edits_at_wraps_include_joining_letters_and_whole_graphemes() {
    let cluster = "e\u{301}";
    let word = "كتَب";
    let text = format!("{cluster}{word}  z");
    let state = ParagraphState::new(
        text,
        TextStyle {
            overflow_wrap: OverflowWrap::Anywhere,
            ..Default::default()
        },
        Settings {
            width: LayoutUnit::from_raw(64),
            ..Default::default()
        },
        Epoch(0),
        &mut DeterministicShaper { em: 1. },
        None,
    )
    .unwrap();
    let first = cluster.len();
    let inside = first + "ك".len();
    let end = first + word.len();
    assert!(state.lines().iter().any(|l| l.source.start == inside));
    assert_eq!(state.expanded_edge(1, false), first);
    assert_eq!(state.expanded_edge(first, true), 0);
    assert_eq!(state.expanded_edge(inside, true), first);
    assert_eq!(state.expanded_edge(inside, false), end);
    assert_eq!(state.expanded_edge(end + 1, true), end);
    assert_eq!(state.expanded_edge(end + 1, false), end + 2);
}
