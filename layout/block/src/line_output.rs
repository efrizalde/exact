use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::BTreeMap;
use exact_layout::no_std_collections::HashMap;
use exact_text::lines::{Line, PlacedInline, PlacedTextRange, Prepared};
/// Installed by the first inline line. Block flow without inline content
/// has no line allocator, interner or coordinate translation to link.
pub(super) trait PendingLines {
    fn push(&mut self, record: LineRecord);
    /// The line being written.
    fn last_mut(&mut self) -> &mut LineRecord;
    fn publish(&mut self, arena: &FragmentArena, budget: &mut Budget) -> Option<LinesId>;
    fn shift_one(&mut self, line: &mut usize, coordinate: &mut usize, dy: U) -> bool;
    /// Hands every line still held to the arena, which frees one a step.
    fn retire(&mut self, arena: &FragmentArena);
}
/// The lines of one chunk. A list grows by chunks, so writing a line never moves the
/// lines before it, and a list of one chunk is published as it stands.
const LINES_PER_CHUNK: usize = 256;
/// The parts of its lines a call hashes without a charge: what one step of a line
/// writes, and the rest of a line of ordinary length.
const PARTS: usize = 256;
/// A block's lines and the hash of what is written of them. A line is
/// written only while it is the last, and a glyph once written does not
/// change: what was written is hashed when the lines are next asked for, 256
/// parts of it at most, so no call hashes a line whole and publishing hashes
/// what is left, 256 parts a charge. Shifted lines are hashed again there.
#[derive(Default)]
pub(super) struct Pending {
    chunks: Vec<Vec<LineRecord>>,
    hash: LinesHash,
    /// Publication of more than one chunk: the list being filled, and the lines
    /// still to move into it, 256 a charge.
    gather: Option<(Vec<LineRecord>, Gathered)>,
    lookup: Option<LineIntern>,
}
type Gathered = core::iter::Flatten<alloc::vec::IntoIter<Vec<LineRecord>>>;
impl Pending {
    fn len(&self) -> usize {
        let last = self.chunks.last().map_or(0, Vec::len);
        self.chunks.len().saturating_sub(1) * LINES_PER_CHUNK + last
    }
    /// Hashes the first `lines` lines where they are not yet, `left` parts at most;
    /// whether all of them are.
    fn hashed(&mut self, lines: usize, left: &mut usize) -> bool {
        while self.hash.lines() < lines {
            let line = self.hash.lines();
            let record = &self.chunks[line / LINES_PER_CHUNK][line % LINES_PER_CHUNK];
            if !self.hash.add_part(record, left) {
                return false;
            }
        }
        true
    }
    /// Hashes what was written since the lines were last asked for, `PARTS` parts of
    /// it at most: the lines before the last, and then the last line's glyphs. A line
    /// that holds more than that beside its glyphs is caught up with by the calls
    /// that follow, and by its publication.
    fn written(&mut self) {
        let mut left = PARTS;
        if !self.hashed(self.len().saturating_sub(1), &mut left) {
            return;
        }
        if let Some(last) = self.chunks.last().and_then(|chunk| chunk.last()) {
            self.hash.add_glyphs(last, &mut left);
        }
    }
}
impl PendingLines for Pending {
    fn push(&mut self, record: LineRecord) {
        self.written();
        match self.chunks.last_mut() {
            Some(chunk) if chunk.len() < LINES_PER_CHUNK => chunk.push(record),
            None => self.chunks.push(vec![record]),
            Some(_) => {
                let mut chunk = Vec::with_capacity(LINES_PER_CHUNK);
                chunk.push(record);
                self.chunks.push(chunk);
            }
        }
    }
    fn last_mut(&mut self) -> &mut LineRecord {
        self.written();
        let chunk = self.chunks.last_mut().expect("a line is being written");
        chunk.last_mut().expect("a chunk holds a line")
    }
    fn publish(&mut self, arena: &FragmentArena, budget: &mut Budget) -> Option<LinesId> {
        if self.lookup.is_none() {
            // The hash is finished over the lines where they stand, before they are
            // gathered: `PARTS` parts with the call, and as many more for its one charge.
            if self.gather.is_none() {
                let (lines, mut left) = (self.len(), PARTS);
                if !self.hashed(lines, &mut left) {
                    left = PARTS;
                    if !budget.charge(1) || !self.hashed(lines, &mut left) {
                        return None;
                    }
                }
            }
            let records = if self.chunks.len() <= 1 && self.gather.is_none() {
                self.chunks.pop().unwrap_or_default()
            } else {
                let lines = self.len();
                let (list, rest) = self.gather.get_or_insert_with(|| {
                    let rest = core::mem::take(&mut self.chunks).into_iter().flatten();
                    (Vec::with_capacity(lines), rest)
                });
                if list.len() < list.capacity() {
                    if !budget.charge(1) {
                        return None;
                    }
                    list.extend(rest.by_ref().take(LINES_PER_CHUNK));
                    if list.len() < list.capacity() {
                        return None;
                    }
                }
                self.gather.take().unwrap().0
            };
            self.lookup = Some(LineIntern::new(records, &self.hash));
        }
        arena.poll_lines(self.lookup.as_mut().unwrap(), budget)
    }
    fn retire(&mut self, arena: &FragmentArena) {
        arena.retire_values(core::mem::take(&mut self.chunks).into_iter().flatten());
        if let Some((list, rest)) = self.gather.take() {
            arena.retire_values(list);
            arena.retire_values(rest);
        }
        if let Some(records) = self.lookup.take().and_then(LineIntern::into_records) {
            arena.retire_values(records);
        }
    }
    fn shift_one(&mut self, index: &mut usize, coordinate: &mut usize, dy: U) -> bool {
        if !self.hash.is_empty() {
            self.hash = LinesHash::default();
        }
        let chunk = self.chunks.get_mut(*index / LINES_PER_CHUNK);
        let Some(line) = chunk.and_then(|chunk| chunk.get_mut(*index % LINES_PER_CHUNK)) else {
            return false;
        };
        let i = *coordinate;
        let y = if i == 0 {
            &mut line.origin.y
        } else if i <= line.glyphs.len() {
            &mut line.glyphs[i - 1].position.y
        } else if i <= line.glyphs.len() + line.text_ranges.len() {
            &mut line.text_ranges[i - line.glyphs.len() - 1].position.y
        } else {
            &mut line.atomics[i - line.glyphs.len() - line.text_ranges.len() - 1]
                .bounds
                .y
        };
        *y = *y + dy;
        *coordinate += 1;
        if *coordinate == 1 + line.glyphs.len() + line.atomics.len() + line.text_ranges.len() {
            *coordinate = 0;
            *index += 1;
        }
        true
    }
}
pub(super) struct LineOutput {
    line: Line,
    ranges: Vec<PlacedTextRange>,
    offset: LayoutPoint,
    glyph: usize,
    atomic: usize,
    piece: usize,
    /// The line's inline content area, top and bottom from the line box's
    /// top, measured from the engine's baselines.
    block_extent: [U; 2],
    inline_extent: [U; 2],
    font_edges: Option<(usize, [U; 2])>,
    /// The next flow cell to visit, and the end of the line's cells.
    cells: [usize; 2],
    /// The last glyphless or padded cell's font area.
    cell_extent_cache: Option<(usize, [U; 2])>,
    /// Each positioned box on the line and its place's resolved bidi level,
    /// with `BOXED` when an empty inline box stands before it on the line.
    out_of_flow: HashMap<NodeKey, u32>,
    /// An empty inline box has been met on the line.
    boxed: bool,
    /// The line holds only positioned boxes' places.
    placeholders: bool,
    /// The paragraph's direction on this line.
    direction: Direction,
    /// Whether the places below have been read.
    places_read: bool,
    /// The inline positions of the line's positioned boxes, in visual
    /// order, read with it.
    places: Vec<i32>,
}

/// The accumulated relative offset of each inline box of a paragraph, by
/// box index and by node; empty when no inline box is relatively
/// positioned (CSS 2 §9.4.3: the box and its contents move after the line
/// is laid out, and its advance stays where it was).
#[derive(Default)]
pub(super) struct Shifts {
    scanned: usize,
    relative: bool,
    by_box: Vec<LayoutPoint>,
    by_node: HashMap<NodeKey, LayoutPoint>,
}

impl Shifts {
    pub fn advance(
        &mut self,
        f: &MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        prepared: &Prepared,
    ) -> Result<bool, UnitDiagnostic> {
        let boxes = &prepared.itemization.boxes;
        if !self.relative {
            let end = (self.scanned + 32).min(boxes.len());
            self.relative = boxes[self.scanned..end]
                .iter()
                .any(|b| ctx.tree.style(b.node).position == Position::Relative);
            self.scanned = end;
            if !self.relative {
                return Ok(end == boxes.len());
            }
            self.by_box.reserve(boxes.len());
            self.by_node.reserve(boxes.len());
        }
        let at = self.by_box.len();
        let end = (at + 32).min(boxes.len());
        let basis = f.child_percent_basis();
        let writing = ctx.tree.style(ctx.node).writing;
        let calc = ctx.tree.calc_table();
        for b in &boxes[at..end] {
            let mut shift = b.parent.map_or(LayoutPoint::default(), |p| self.by_box[p]);
            let style = ctx.tree.style(b.node);
            if style.position == Position::Relative {
                shift = translate(shift, relative_offset(style.inset, basis, writing, calc)?);
            }
            self.by_box.push(shift);
            self.by_node.insert(b.node, shift);
        }
        Ok(end == boxes.len())
    }

    fn cell(&self, prepared: &Prepared, cell: usize) -> LayoutPoint {
        match prepared.itemization.context(cell) {
            Some(b) if !self.by_box.is_empty() => self.by_box[b],
            _ => LayoutPoint::default(),
        }
    }

    fn node(&self, node: NodeKey) -> LayoutPoint {
        self.by_node.get(&node).copied().unwrap_or_default()
    }
}

/// The font's content area relative to the placed baseline (CSS Inline 3 §5).
fn font_extents(style: &TextStyle, shaper: &mut impl Shaper) -> Result<[U; 2], UnitDiagnostic> {
    let metrics = shaper.metrics(style.font.font);
    Ok([
        U::saturating_from_f64(-f64::from(metrics.ascent), Rounding::Floor)?,
        U::saturating_from_f64(f64::from(metrics.descent), Rounding::Ceil)?,
    ])
}
/// Marks a place an empty inline box stands before on its line.
const BOXED: u32 = 1 << 8;

impl LineOutput {
    /// `placeholders` says the line holds nothing but positioned boxes'
    /// places: like a line of only empty inline boxes, it is a phantom line
    /// (CSS 2 §9.4.2), zero-height and not in the flow.
    pub fn new(
        f: &mut MeasuredBlockFrame,
        mut line: Line,
        mut offset: LayoutPoint,
        inline_shift: U,
        placeholders: bool,
        direction: Direction,
    ) -> Self {
        let ranges = core::mem::take(&mut line.text_ranges);
        let phantom = line.empty_inline_line || placeholders;
        if placeholders {
            line.height = Z;
            line.baseline = Z;
        }
        if !phantom {
            f.adjoins = false;
            f.has_content = true;
            f.pending = MarginStrut::default();
            f.cleared_end_margin = false;
        }
        // A phantom line (CSS 2 §9.4.2: only empty inline boxes) is not in
        // the flow: the cursor and the pending margin stay as they were.
        if !phantom {
            f.cursor = LayoutSum::ZERO
                .add_unit(offset.y)
                .add_unit(line.block)
                .add_unit(line.height);
        }
        if !placeholders {
            f.width = f.width.max(line.origin + line.used + inline_shift);
        }
        offset.x = offset.x + inline_shift;
        if !phantom {
            let baseline = logical::line_offset(f.space.writing.mode, line.height, line.baseline);
            f.baseline(Some(baseline), Some(baseline), offset.y + line.block);
        }
        f.lines
            .get_or_insert_with(|| Box::<Pending>::default())
            .push(LineRecord {
                bytes: line.bytes.clone(),
                source: line.source.clone(),
                origin: point(offset.x + line.origin, offset.y + line.block),
                height: line.height,
                baseline: line.baseline,
                used: line.used,
                forced: line.forced,
                selection_extension: line
                    .selection_extension
                    .as_ref()
                    .map(|(extent, _)| extent.clone()),
                glyphs: Vec::with_capacity(line.glyphs.len()),
                text_ranges: Vec::with_capacity(ranges.len()),
                atomics: Vec::with_capacity(line.atomics.len()),
                inline_extent: [Z; 2],
            });

        let left = offset.x + line.origin;
        let scroll = line
            .selection_extension
            .as_ref()
            .map_or(Z, |(_, advance)| *advance);
        Self {
            ranges,
            block_extent: [U::MAX, U::MIN],
            inline_extent: [
                left + scroll.min(Z),
                left + line.scrollable_width + scroll.max(Z),
            ],
            font_edges: None,
            cells: [usize::MAX; 2],
            cell_extent_cache: None,
            out_of_flow: HashMap::new(),
            boxed: false,
            placeholders,
            direction,
            places_read: false,
            places: Default::default(),
            line,
            offset,
            glyph: 0,
            atomic: 0,
            piece: 0,
        }
    }

    fn publish_overflow(&self, f: &mut MeasuredBlockFrame, ctx: &StepContext<'_>) {
        // CSS Overflow 3 §2.2 and CSS Inline 3 §5: the line box and its
        // inline content area contribute separately. End padding follows flow.
        let top = self.offset.y + self.line.block;
        let extent = if self.block_extent[0] <= self.block_extent[1] {
            [
                self.block_extent[0].min(Z),
                self.block_extent[1].max(self.line.height),
            ]
        } else {
            [Z, self.line.height]
        };
        let start = top + extent[0];
        let padding = f
            .scroll_content()
            .is_some()
            .then_some(f.metrics.padding.bottom)
            .unwrap_or(Z);
        let end = top + extent[1].max(self.line.height + padding);
        let [left, right] = self.inline_extent;
        if f.scroll_content().is_none() {
            f.include_overflow(
                LayoutRect {
                    x: left,
                    y: start,
                    width: right - left,
                    height: end - start,
                },
                LayoutPoint::default(),
            );
        }
        let parent_padding = f.metrics.padding;
        if let Some(scroll) = f.scroll_content_mut() {
            scroll.include_flow(
                point(left, start),
                LayoutSize {
                    width: right - left,
                    height: end - start,
                },
                LayoutSides::default(),
                LayoutSides {
                    bottom: Z,
                    ..parent_padding
                },
                ctx.tree.style(ctx.node).writing.reversed_physical_axes(),
            );
        }
    }

    /// At most 128 of the line's flow cells a call. Tabs emit no glyph.
    fn visit_cells(
        &mut self,
        prepared: &Prepared,
        box_edges: &HashMap<usize, Vec<(usize, [U; 2])>>,
        fragments: &BTreeMap<NodeKey, FragmentId>,
        shaper: &mut impl Shaper,
    ) -> Result<bool, UnitDiagnostic> {
        let flow = &prepared.flow;
        if self.cells[0] == usize::MAX {
            self.cells = [
                flow.index(self.line.bytes.start),
                flow.index(self.line.bytes.end),
            ];
        }
        let [start, end] = self.cells;
        let stop = end.min(start + 128);
        for (i, cell) in flow.cells[start..stop].iter().enumerate() {
            let index = start + i;
            self.boxed |= cell.is_empty_inline();
            // An atomic with no fragment of its own is a positioned box.
            if let Some(atomic) = flow.atomic(index) {
                let node = atomic.node;
                if !fragments.contains_key(&node) {
                    let level = prepared.bidi.level(index);
                    let level = u32::from(level.unwrap_or(prepared.bidi.base));
                    let boxed = if self.boxed { BOXED } else { 0 };
                    self.out_of_flow.insert(node, level | boxed);
                }
            }
            let cell_style = flow.style(index);
            let style = &prepared.styles[cell_style];
            if style.vertical_align != VerticalAlign::Baseline {
                continue;
            }
            let tab = cell.is_tab();
            // Shifted pieces have already measured the aligned border area.
            let boxes = (!self.line.shifted_baselines)
                .then(|| box_edges.get(&cell_style))
                .flatten();
            if !tab && boxes.is_none() {
                continue;
            }
            let extent = match self.cell_extent_cache {
                Some((previous, extent)) if previous == cell_style => extent,
                _ => {
                    let mut extent = font_extents(style, shaper)?;
                    for &(font, [above, below]) in boxes.into_iter().flatten() {
                        let edges = font_extents(&prepared.styles[font], shaper)?;
                        extent = [
                            extent[0].min(edges[0] - above),
                            extent[1].max(edges[1] + below),
                        ];
                    }
                    extent
                }
            };
            self.cell_extent_cache = Some((cell_style, extent));
            // A glyphless tab sits on its box's placed baseline, which a
            // shifted box moves off the line's.
            let baseline = match (tab, prepared.itemization.context(index)) {
                (true, Some(b)) => {
                    let node = prepared.itemization.boxes[b].node;
                    self.line
                        .pieces
                        .iter()
                        .find(|p| p.node == node && p.extent_of.is_none())
                        .map_or(self.line.baseline, |p| p.baseline)
                }
                _ => self.line.baseline,
            };
            self.block_extent[0] = self.block_extent[0].min(baseline + extent[0]);
            self.block_extent[1] = self.block_extent[1].max(baseline + extent[1]);
        }
        self.cells[0] = stop;
        Ok(stop == end)
    }

    pub fn step(
        &mut self,
        f: &mut MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        fragments: &BTreeMap<NodeKey, FragmentId>,
        piece_indices: &mut HashMap<NodeKey, u32>,
        prepared: &Prepared,
        box_edges: &HashMap<usize, Vec<(usize, [U; 2])>>,
        shifts: &Shifts,
        shaper: &mut impl Shaper,
        _budget: &mut Budget,
    ) -> Result<bool, UnitDiagnostic> {
        if !self.visit_cells(prepared, box_edges, fragments, shaper)? {
            return Ok(false);
        }
        #[cfg(all(test, debug_assertions))]
        if f.place_excess == Some(crate::place_seed::Excess::Reread) {
            self.places_read = false;
            self.places.clear();
        }
        if !self.out_of_flow.is_empty() {
            self.read_line_places(f, fragments);
        }
        let record = f.lines.as_mut().unwrap().last_mut();
        let line = &self.line;
        let offset = self.offset;
        let end = (self.glyph + 128).min(line.glyphs.len());
        for g in &line.glyphs[self.glyph..end] {
            let cell = prepared.flow.index(g.glyph.cluster as usize);
            let style = prepared.flow.style(cell);
            let edges = match self.font_edges {
                Some((previous, edges)) if previous == style => edges,
                _ => font_extents(&prepared.styles[style], shaper)?,
            };
            self.font_edges = Some((style, edges));
            self.block_extent[0] = self.block_extent[0].min(g.baseline + edges[0]);
            self.block_extent[1] = self.block_extent[1].max(g.baseline + edges[1]);
            let shift = shifts.cell(prepared, cell);
            record.glyphs.push(LineGlyph {
                glyph: g.glyph.clone(),
                face: g.font.0,
                source: g.source.clone(),
                position: point(
                    offset.x + g.inline + shift.x,
                    offset.y + line.block + g.baseline + shift.y,
                ),
            });
        }

        self.glyph = end;
        if end < line.glyphs.len() {
            return Ok(false);
        }
        let first_range = record.text_ranges.len();
        let end_range = (first_range + 128).min(self.ranges.len());
        for item in &self.ranges[first_range..end_range] {
            let shift = shifts.cell(prepared, prepared.flow.index(item.byte));
            let mut range = item.range.clone();
            range.position = translate(
                range.position,
                point(offset.x + shift.x, offset.y + line.block + shift.y),
            );
            record.text_ranges.push(range);
        }
        if end_range < self.ranges.len() {
            return Ok(false);
        }
        if let Some(piece) = line.pieces.get(self.piece) {
            let style = &prepared.styles[piece.style];
            let extent = font_extents(style, shaper)?;
            let shift = shifts.node(piece.extent_of.unwrap_or(piece.node));
            if let Some(point) =
                self.publish_piece(f, ctx, piece, extent, piece_indices, fragments, shift)?
            {
                self.inline_extent[0] = self.inline_extent[0].min(point);
                self.inline_extent[1] = self.inline_extent[1].max(point);
            }
            self.piece += 1;
            #[cfg(debug_assertions)]
            {
                _budget.layout_work.inline_pieces += 1;
            }
            return Ok(false);
        }

        if self.atomic == 0 {
            // The line's scrollable inline extent, final once its pieces are
            // placed: the justified ranges and each inline box's edges.
            record.inline_extent = self.inline_extent;
            if !self.placeholders {
                self.publish_overflow(f, ctx);
            }
        }
        if let Some(a) = line.atomics.get(self.atomic) {
            f.lines
                .as_mut()
                .unwrap()
                .last_mut()
                .atomics
                .push(LineAtomic {
                    node: a.node,
                    source: a.source.clone(),
                    bounds: LayoutRect {
                        x: a.inline + offset.x,
                        y: line.block + a.top + offset.y,
                        width: a.size.width,
                        height: a.size.height,
                    },
                });

            if let Some(&id) = fragments.get(&a.node) {
                let style = ctx.tree.style(a.node);
                let parent_writing = ctx.tree.style(ctx.node).writing;
                let calc = ctx.tree.calc_table();
                let m = sides(style.margin, f.metrics.inner(0), calc)?;
                let lm = logical::LogicalMargins::from_physical(parent_writing, m);
                let top =
                    logical::line_offset(parent_writing.mode, line.height - a.size.height, a.top);
                let pos = translate(offset, point(a.inline, line.block + top));
                let mut at = translate(pos, point(lm.inline_low, lm.block_start));
                if style.position == Position::Relative {
                    // CSS 2 §9.4.3: the box moves after the line is laid
                    // out; its advance and baseline stay where they were.
                    let basis = f.child_percent_basis();
                    let shift = relative_offset(style.inset, basis, parent_writing, calc)?;
                    at = translate(
                        at,
                        logical::physical_shift_to_logical(parent_writing, shift),
                    );
                }
                f.place(ctx, id, at);
            } else {
                let pos = translate(offset, point(a.inline, line.block + a.top));
                let (static_position, static_writing) = self.static_position(f, ctx, a.node, pos);
                let static_rect = f.place_alignment(ctx, a.node).ok().flatten();
                f.extras().pending_oof.push_back(OutOfFlow {
                    node: a.node,
                    static_position,
                    static_writing,
                    containing_block: None,
                    // Refused, if at all, when the box joined the run.
                    static_rect,
                });
            }
            self.atomic += 1;
        }
        Ok(self.atomic == line.atomics.len())
    }

    /// CSS 2.2 §10.3.7: the static position of a positioned box on this
    /// line is the corner of its hypothetical box. An inline-level one sits
    /// at its place in the line, at the line box's top, its inline start on
    /// the side its resolved bidi level reads from. A block-level one starts
    /// at the container's inline-start content edge, below the line when
    /// in-flow content precedes it there, as the pinned browser places it.
    fn static_position(
        &self,
        f: &MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        node: NodeKey,
        at: LayoutPoint,
    ) -> (LayoutPoint, Writing) {
        let writing = ctx.tree.style(ctx.node).writing;
        let top = self.offset.y + self.line.block;
        if ctx.tree.style(node).hypothetical_inline && f.applies(BlockRule::InlineStaticPosition) {
            let rtl = self
                .out_of_flow
                .get(&node)
                .map_or(writing.direction == Direction::Rtl, |level| level % 2 == 1);
            let direction = if rtl { Direction::Rtl } else { Direction::Ltr };
            return (
                point(at.x, top),
                Writing {
                    direction,
                    ..writing
                },
            );
        }
        let x = match f.metrics.inner(0) {
            Some(inner) if writing.direction == Direction::Rtl => f.metrics.start.x + inner,
            _ => f.metrics.start.x,
        };
        // Preceded: the line's content reaches past the box's place on the
        // line's inline-start side, read in visual order from that side, or
        // an empty inline box stands before the place where the place
        // reads in the line's direction: the box has a fragment on the
        // line though no extent.
        let start = self.offset.x + self.line.origin;
        let rtl = self.direction == Direction::Rtl;
        let boxed = f.applies(BlockRule::BoxBeforeBlockPlace)
            && self
                .out_of_flow
                .get(&node)
                .is_some_and(|l| l & BOXED != 0 && (l % 2 == 1) == rtl);
        let preceded = !f.applies(BlockRule::BlockStaticPositionOnLine)
            || boxed
            || match self.direction {
                Direction::Rtl => at.x < start + self.line.used,
                Direction::Ltr => at.x > start,
            };
        let y = if preceded {
            top + self.line.height
        } else {
            top
        };
        (point(x, y), writing)
    }

    /// The places of the line's positioned boxes, in visual order: one read
    /// of the line's atomics, for a line that holds a positioned box.
    fn read_line_places(
        &mut self,
        f: &mut MeasuredBlockFrame,
        fragments: &BTreeMap<NodeKey, FragmentId>,
    ) {
        if self.places_read {
            return;
        }
        self.places_read = true;
        #[cfg(debug_assertions)]
        {
            f.place_reads += self.line.atomics.len() as u32;
        }
        let _ = &f;
        for a in &self.line.atomics {
            if a.size.width == Z && !fragments.contains_key(&a.node) {
                self.places.push(a.inline.raw());
            }
        }
    }

    fn publish_piece(
        &self,
        f: &mut MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        piece: &PlacedInline,
        extent: [U; 2],
        indices: &mut HashMap<NodeKey, u32>,
        fragments: &BTreeMap<NodeKey, FragmentId>,
        shift: LayoutPoint,
    ) -> Result<Option<U>, UnitDiagnostic> {
        // A positioned box's place on the line is no content of the culled
        // box around it: it adds no rectangle (CSS 2.2 §10.3.7).
        if piece.atomic.is_some()
            && piece.extent_of.is_none()
            && piece.width == Z
            && self.places.binary_search(&piece.inline.raw()).is_ok()
        {
            return Ok(None);
        }
        // A culled box's rectangle is its own text's content area, a
        // descendant box's border area or an atomic inline's border box; its
        // own padding and border are zero.
        let source = piece.extent_of.unwrap_or(piece.node);
        let style = ctx.tree.style(source);
        let calc = ctx.tree.calc_table();
        let mut padding = sides(style.padding, f.metrics.inner(0), calc)?;
        let mut border = style.border;
        if !piece.edges[0] {
            padding.left = Z;
            border.left = Z;
        }
        if !piece.edges[1] {
            padding.right = Z;
            border.right = Z;
        }
        let (mut inline, mut width) = (piece.inline, piece.width);
        let (top, height) = if self.line.empty_inline_line || self.placeholders {
            (Z, Z)
        } else if let (Some([top, _]), Some(&id)) = (
            piece.atomic,
            piece.extent_of.and_then(|n| fragments.get(&n)),
        ) {
            let m = sides(style.margin, f.metrics.inner(0), calc)?;
            let size = ctx.arena.with(id, |f| f.size);
            inline = inline + m.left;
            width = size.width;
            (padding, border) = Default::default();
            (top + m.top, size.height)
        } else {
            (
                piece.baseline + extent[0] - padding.top - border.top,
                extent[1] - extent[0] + padding.top + padding.bottom + border.top + border.bottom,
            )
        };
        if piece.extent_of.is_some() {
            (padding, border) = Default::default();
        }
        let offset = translate(
            translate(self.offset, point(inline, self.line.block + top)),
            shift,
        );
        let size = LayoutSize { width, height };
        // Hanging white space inside the piece takes no part in its
        // scrollable overflow (the pinned browser's closing-edge controls).
        let mut overflow = LayoutRect {
            width: size.width,
            height: size.height,
            ..LayoutRect::default()
        };
        if let Some([a, b]) = self.line.hanging {
            let overlap = (b.min(inline + width) - a.max(inline)).max(Z);
            if a + b > inline + inline + width {
                overflow.width = overflow.width - overlap;
            } else {
                overflow.x = overlap;
                overflow.width = overflow.width - overlap;
            }
        }
        let index = indices.entry(piece.node).or_default();
        let id = ctx.arena.insert(Fragment {
            node: piece.node,
            index: *index,
            key: (ctx.key.unwrap().0, ctx.tree.epoch(piece.node)),
            size,
            padding,
            border,
            overflow,
            ..Fragment::default()
        });
        *index += 1;
        f.extras().refs.push(id);
        f.place(ctx, id, offset);
        // A zero-width inline can place a point beyond the line's text.
        // Hanging space does not move the line's scrollable edge.
        Ok((width == Z && height > Z && self.line.hanging.is_none()).then_some(offset.x))
    }
}

/// Line box tops and heights in record order.
pub fn line_boxes(lines: &[LineRecord]) -> Vec<(U, U)> {
    lines.iter().map(|l| (l.origin.y, l.height)).collect()
}

pub fn cut_lines(lines: &[LineRecord], from: U, to: U, dy: U) -> Vec<LineRecord> {
    cut_lines_with_baselines(lines, from, to, dy).0
}
/// Keep the lines in the cut and translate their fragment-relative coordinates.
pub fn cut_lines_with_baselines(
    lines: &[LineRecord],
    from: U,
    to: U,
    dy: U,
) -> (Vec<LineRecord>, Baselines) {
    let mut out = Vec::new();
    let mut baselines = Baselines::default();
    for source in lines
        .iter()
        .filter(|l| from <= l.origin.y && l.origin.y < to)
    {
        let mut line = source.clone();
        line.origin.y = line.origin.y + dy;
        for glyph in &mut line.glyphs {
            glyph.position.y = glyph.position.y + dy;
        }
        for range in &mut line.text_ranges {
            range.position.y = range.position.y + dy;
        }
        for atomic in &mut line.atomics {
            atomic.bounds.y = atomic.bounds.y + dy;
        }
        let baseline = line.origin.y + line.baseline;
        baselines.first.get_or_insert(baseline);
        baselines.last = Some(baseline);
        out.push(line);
    }
    (out, baselines)
}

pub fn line_inline_extents(lines: &[LineRecord]) -> Vec<(U, U)> {
    lines.iter().map(|l| (l.origin.x, l.used)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call that publishes lines hashes 512 parts of a shifted line at most, and
    /// gathers one chunk of them, whether it is offered a unit or every unit.
    #[test]
    fn a_call_publishes_a_bounded_part_whatever_its_budget() {
        let calls = |lines: usize, parts: usize, units: u32| {
            let arena = FragmentArena::default();
            let mut pending = Pending::default();
            for _ in 0..lines {
                let range = LineTextRange {
                    character: ' ',
                    source: 0..1,
                    position: LayoutPoint::default(),
                    width: U::ZERO,
                };
                pending.push(LineRecord {
                    text_ranges: vec![range; parts],
                    ..Default::default()
                });
            }
            assert!(pending.shift_one(&mut 0, &mut 0, U::ZERO));
            let mut publish = || pending.publish(&arena, &mut Budget::new(units)).is_none();
            (1..).take_while(|_| publish()).count() + 1
        };
        for units in [1, u32::MAX] {
            assert!(calls(1, 4_096, units) >= 4_096 / 512, "a shifted line");
            assert!(calls(1_024, 0, units) >= 4, "four chunks");
        }
    }
}
