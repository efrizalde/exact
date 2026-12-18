use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::{
    future::Future,
    pin::Pin,
    task::{Context, Poll, Waker},
};

/// Paragraph analysis, shaping and width accumulation, retained between charges.
pub struct Preparation<S> {
    task: Pin<Box<dyn Future<Output = Result<(Prepared, S), LayoutRefusal>>>>,
}

impl<S: Shaper + 'static> Preparation<S> {
    /// Start collecting items for a paragraph owned by a layout job.
    pub fn collect_items(releases: exact_layout::FragmentArena) -> Items {
        Items::with_releases(releases)
    }

    pub fn new(
        mut items: Items,
        styles: alloc::rc::Rc<Vec<TextStyle>>,
        mut settings: Settings,
        mut shaper: S,
        basis: Option<LayoutUnit>,
        calc: &CalcTable,
        intrinsic: Option<Available>,
        releases: exact_layout::FragmentArena,
    ) -> Result<Self, LayoutRefusal> {
        items.attach_releases(releases.clone());
        settings.resolve_indent(&styles, basis, Some(calc))?;
        let task = Box::pin(async move {
            let mut work = crate::work::Work::scheduled(releases);
            for (i, style) in styles.iter().enumerate() {
                charge!(work);
                settings.admit_style(style, i == 0)?;
            }
            let mut prepared =
                Prepared::prepare_steps(&items, styles, settings, &mut shaper, None, false, work)
                    .await?;
            drop(items);
            if let Some(offer) = intrinsic {
                prepared.set_filter(if offer == Available::MinContent {
                    BreakFilter::MinContent
                } else {
                    BreakFilter::MaxContent
                });
            }
            Ok((prepared, shaper))
        });
        Ok(Self { task })
    }
    /// One group of preparation steps or the next request to the host.
    pub fn step(&mut self, budget: &mut Budget) -> Poll<Result<(Prepared, S), LayoutRefusal>> {
        if !budget.charge(1) {
            return Poll::Pending;
        }
        self.task
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
    }
}

fn tab_space_run(
    run: &itemize::Run,
    root: &TextStyle,
    shaper: &mut dyn Shaper,
    tab_face: &mut Option<Option<FontId>>,
) -> itemize::Run {
    let mut space = run.clone();
    space.bytes = 0..1;
    space.style = 0;
    if let Some(font) = *tab_face.get_or_insert_with(|| {
        shaper
            .fallback(" ", &root.font, root.lang)
            .first()
            .map(|&(_, font)| font)
    }) {
        space.font = font;
    }
    space
}

impl Prepared {
    /// Switches a `MaxContent`-prepared paragraph to the `MinContent` break
    /// filter in O(1) without mutating the immutable `PreparedCore::breaks`.
    pub fn switch_to_min_intrinsic_step(
        &mut self,
        _cursor: &mut usize,
        _kept: &mut usize,
        _budget: &mut Budget,
    ) -> bool {
        self.set_filter(BreakFilter::MinContent);
        true
    }
    pub(crate) fn prepare_editable(
        items: &Items,
        styles: &[TextStyle],
        settings: Settings,
        shaper: &mut dyn Shaper,
        seed: Option<(&bidi::Checkpoint, BreakState)>,
    ) -> Result<Self, LayoutRefusal> {
        Self::prepare_mode(items, styles, settings, shaper, seed, true)
    }

    pub(super) fn prepare_mode(
        items: &Items,
        styles: &[TextStyle],
        settings: Settings,
        shaper: &mut dyn Shaper,
        seed: Option<(&bidi::Checkpoint, BreakState)>,
        editable: bool,
    ) -> Result<Self, LayoutRefusal> {
        crate::work::finish(Self::prepare_steps(
            items,
            alloc::rc::Rc::new(styles.to_vec()),
            settings,
            shaper,
            seed,
            editable,
            crate::work::Work::default(),
        ))
    }

    async fn prepare_steps(
        items: &Items,
        owned_styles: alloc::rc::Rc<Vec<TextStyle>>,
        settings: Settings,
        shaper: &mut dyn Shaper,
        seed: Option<(&bidi::Checkpoint, BreakState)>,
        editable: bool,
        mut work: crate::work::Work,
    ) -> Result<Self, LayoutRefusal> {
        let styles = &owned_styles[..];
        let work = &mut work;
        let mut flow = whitespace::collapsed(
            items,
            styles,
            settings.applies(PlaceRule::Collapsing),
            settings.applies(PlaceRule::CollapsedBox),
            work,
        )
        .await;
        // Reuse the shaper's copy so each run can compare text by identity.
        let scheduled = work.can_wait_for_shaping;
        if scheduled {
            let known = loop {
                match shaper.poll_text(&flow.text) {
                    Poll::Ready(known) => break known,
                    Poll::Pending => crate::work::checkpoint().await,
                }
            };
            flow.text = known.unwrap_or(flow.text);
        }
        let default_base = u8::from(settings.direction == Direction::Rtl);
        let cells = flow.cells.len();
        let mut start = 0;
        let mut parts = Vec::new();
        if flow.text.is_ascii() {
            let mut offset = 0usize;
            for chunk in flow.text.as_bytes().chunks(256) {
                if work.due_chunk(chunk.len()) {
                    crate::work::checkpoint().await;
                }
                for (k, &b) in chunk.iter().enumerate() {
                    if b < 0x20 && matches!(b, b'\n' | b'\r' | 0x0B | 0x0C | 0x1C..=0x1E) {
                        parts.push(offset + k + 1);
                    }
                }
                offset += chunk.len();
            }
        } else {
            for (i, ch) in flow.text.char_indices() {
                charge!(work);
                let is_break = if ch.is_ascii() {
                    matches!(ch, '\n' | '\r' | '\x0B' | '\x0C' | '\x1C'..='\x1E')
                } else {
                    crate::linebreak::mandatory(line_break_class(ch))
                        || exact_text_tables::bidi_class(ch) == exact_text_tables::BidiClass::B
                };
                if is_break {
                    parts.push(i + ch.len_utf8());
                }
            }
        }
        if start < flow.text.len() && parts.last() != Some(&flow.text.len()) {
            parts.push(flow.text.len());
        }
        let style0 = &styles[0];
        let (open0, close0) = if matches!(
            style0.unicode_bidi,
            UnicodeBidi::BidiOverride | UnicodeBidi::IsolateOverride
        ) {
            bidi::controls(UnicodeBidi::BidiOverride, settings.direction)
        } else {
            ("", "")
        };
        let compact_pure_ltr = !editable && flow.space_or_hyphen_shapes.is_empty();
        let (mut merged, mut bases) = if parts.len() == 1 && open0.is_empty() {
            let part = &flow.text[..parts[0]];
            let base = (style0.unicode_bidi != UnicodeBidi::Plaintext).then_some(default_base);
            let p = if let Some((checkpoint, _)) = seed {
                bidi::resolve_steps(part, None, Some(checkpoint), editable, false, work).await
            } else {
                bidi::resolve_steps(part, base, None, editable, compact_pure_ltr, work).await
            };
            (p, Vec::new())
        } else {
            let mut merged = bidi::resolve("", Some(default_base));
            // Each of these has a place for every cell from the start, so a part of the
            // paragraph added moves none before it.
            let mut bases = Vec::with_capacity(cells);
            for table in [&mut merged.original, &mut merged.classes] {
                table.reserve(cells);
            }
            merged.levels.reserve(cells);
            if editable {
                merged.checkpoints.reserve(cells);
            }
            for end in parts {
                let part = &flow.text[start..end];
                start = end;
                let offset = flow.byte(bases.len());
                let base = (style0.unicode_bidi != UnicodeBidi::Plaintext).then_some(merged.base);
                let wrapped = if open0.is_empty() {
                    String::new()
                } else {
                    format!("{open0}{part}{close0}")
                };
                let p = if let Some((checkpoint, _)) = seed.filter(|_| offset == 0) {
                    bidi::resolve_steps(part, None, Some(checkpoint), editable, false, work).await
                } else {
                    bidi::resolve_steps(
                        if open0.is_empty() { part } else { &wrapped },
                        base,
                        None,
                        editable,
                        false,
                        work,
                    )
                    .await
                };
                let skip = usize::from(!open0.is_empty());
                let r = skip..p.levels.len() - skip;
                let whole = bases.len() + r.len();
                crate::work::grow(work, &mut bases, p.base, whole).await;
                crate::work::extend(work, &mut merged.levels, &p.levels[r.clone()]).await;
                crate::work::extend(work, &mut merged.original, &p.original[r.clone()]).await;
                crate::work::extend(work, &mut merged.classes, &p.classes[r]).await;
                for mut checkpoint in p.checkpoints {
                    charge!(work);
                    checkpoint.byte += offset;
                    merged.checkpoints.push(checkpoint);
                }
            }
            (merged, bases)
        };
        merged.base = bases.first().copied().unwrap_or(merged.base);
        let resolved_default_base = merged.base;
        if !bases.is_empty() && bases.iter().all(|&b| b == resolved_default_base) {
            bases = Vec::new();
        }
        let cluster_starts = crate::grapheme::boundary_steps(&flow.text, cells, work).await;
        let mut itemization =
            itemize::itemize_steps(&flow, styles, &merged, &cluster_starts, shaper, work).await?;
        // Emergency wrapping can emit a break at every grapheme. Reserve
        // once so one more keystroke cannot double the restart table.
        let capacity = if !scheduled
            && styles.len() == 1
            && crate::linebreak::CssLineBreakConfig::from(&styles[0]).emergency()
        {
            cluster_starts.len().saturating_sub(1)
        } else {
            0
        };
        let mut break_states = editable.then(|| Vec::with_capacity(capacity));
        let mut breaks = Vec::with_capacity(capacity);
        let mut parts = crate::work::Parts::default();
        let word_segmentations = for_flow(
            (&flow, &cluster_starts),
            styles,
            shaper,
            seed.map(|s| s.1).unwrap_or_default(),
            [
                PlaceRule::Wrap,
                PlaceRule::EndStays,
                PlaceRule::NewlineRange,
                PlaceRule::PlaceBetweenSpaces,
                PlaceRule::SeparatedPlaces,
            ]
            .map(|rule| settings.applies(rule)),
            work,
            &mut |b| {
                if let Some(states) = &mut break_states {
                    states.push((b.state, b.after_lookahead));
                }
                let point = BreakPoint::new(b.byte, b.kind);
                if scheduled {
                    parts.push(point);
                } else {
                    breaks.push(point);
                }
            },
        )
        .await;
        if scheduled {
            breaks = parts.gather(work).await;
        } else {
            breaks.shrink_to_fit();
        }
        if let Some(states) = &mut break_states {
            states.shrink_to_fit();
        }
        let mut tab_face = None;
        if scheduled && (itemization.runs.len() > 1 || !flow.space_or_hyphen_shapes.is_empty()) {
            if let Some(collector) = shaper.collector() {
                collector.reserve(itemization.runs.len());
                for run in &itemization.runs {
                    charge!(work);
                    let span = flow.index(run.bytes.start)..flow.index(run.bytes.end);
                    if span.len() == 1 && flow.cells[span.start].is_empty_inline() {
                        continue;
                    }
                    shaping::collect_request(
                        collector,
                        &flow.text,
                        run,
                        &styles[run.style],
                        run.bytes.clone(),
                        Default::default(),
                        work,
                    )
                    .await;
                }
                for &i_u32 in &flow.space_or_hyphen_shapes {
                    charge!(work);
                    let i = i_u32 as usize;
                    let c = flow.cells[i];
                    let at = itemization
                        .runs
                        .partition_point(|run| run.bytes.end <= c.byte());
                    let run = &itemization.runs[at];
                    if c.is_tab() {
                        let space = tab_space_run(run, &styles[0], shaper, &mut tab_face);
                        shaping::collect_request(
                            shaper.collector().unwrap(),
                            &" ".into(),
                            &space,
                            &styles[0],
                            0..1,
                            Default::default(),
                            work,
                        )
                        .await;
                    } else if settings.applies(PlaceRule::HyphenBeforeSpace)
                        && whitespace::wraps(styles[flow.style(i)].white_space)
                        && hyphen::following(&flow, styles, &merged.levels, i).is_some()
                    {
                        shaping::collect_request(
                            shaper.collector().unwrap(),
                            &flow.text,
                            run,
                            &styles[flow.style(i)],
                            c.byte()..flow.byte(i + 1),
                            shaping::Edges {
                                hyphen: true,
                                ..Default::default()
                            },
                            work,
                        )
                        .await;
                    }
                }
                while shaper.collector().unwrap().poll_batch().is_pending() {
                    crate::work::checkpoint().await;
                }
            }
        }
        let mut runs = CachedRuns {
            values: Vec::with_capacity(itemization.runs.len()),
            releases: work.releases.clone(),
        };
        let mut run_payload_bytes: usize = 0;
        let mut advances = crate::work::filled(work, 0., cells).await;
        let mut metrics = Vec::with_capacity(itemization.runs.len());
        let mut tabs = vec![];
        let mut spaced_hyphens = Vec::new();
        let mut shape_failure = None;
        let mut accepted = |result: Result<ShapedRun, ShapeFailure>, font| {
            result.unwrap_or_else(|error| {
                shape_failure = Some(error);
                shaping::empty_run(font)
            })
        };
        let mut has_joining_runs = false;
        for run in &mut itemization.runs {
            charge!(work);
            has_joining_runs |= shaping::joining_run(run);
            let style = &styles[run.style];
            let span = flow.index(run.bytes.start)..flow.index(run.bytes.end);
            let mut shaped = if span.len() == 1 && flow.cells[span.start].is_empty_inline() {
                shaping::empty_run(run.font)
            } else {
                accepted(
                    shaping::isolated_steps(
                        shaper,
                        &flow.text,
                        run,
                        style,
                        run.bytes.clone(),
                        Default::default(),
                        work,
                    )
                    .await,
                    run.font,
                )
            };
            if span.len() == 1 {
                let first_cell = flow.cells[span.start];
                if first_cell.is_atomic() {
                    let width = flow.atomic(span.start).unwrap().width;
                    advances[span.start] = width.to_f64();
                    shaped.glyphs = Box::default();
                } else if first_cell.is_forced_break() {
                    shaped.glyphs = Box::default();
                } else if first_cell.is_tab() {
                    // Tab stops are measured in the block container's
                    // space advance (CSS Text 3 §4.2).
                    let root = &styles[0];
                    let space = tab_space_run(run, root, shaper, &mut tab_face);
                    let width = accepted(
                        shaping::isolated_steps(
                            shaper,
                            &" ".into(),
                            &space,
                            root,
                            0..1,
                            Default::default(),
                            work,
                        )
                        .await,
                        space.font,
                    )
                    .glyphs
                    .iter()
                    .map(|g| f64::from(g.advance))
                    .sum::<f64>();
                    let interval = match style.properties.as_deref().and_then(|p| p.tab_size) {
                        Some(exact_layout::TabSize::Length(length)) => length.to_f64(),
                        Some(exact_layout::TabSize::Spaces(count)) => width * f64::from(count),
                        None => width * settings.tab_size,
                    };
                    tabs.push((
                        span.start,
                        TabStop {
                            interval,
                            minimum: width * 0.5,
                        },
                    ));
                    shaped.glyphs = Box::default();
                }
            }
            for glyph in &shaped.glyphs {
                charge!(work);
                advances[flow.index(glyph.cluster as usize)] += f64::from(glyph.advance);
            }
            run.font = shaped.font;
            let m = shaper.metrics(shaped.font);
            metrics.push(m);
            let cached = CachedRun::build(run.clone(), shaped, work).await;
            run_payload_bytes = run_payload_bytes
                .saturating_add(cached.glyphs.len() * core::mem::size_of::<Glyph>())
                .saturating_add(cached.clusters.as_ref().map_or(0, |c| c.len() * 4))
                .saturating_add(match &cached.safe {
                    shaping::SafeBits::Heap(w) => w.len() * 8,
                    _ => 0,
                });
            runs.push(cached);
        }
        let strut = shaper.metrics(styles[0].font.font);
        if metrics.iter().all(|&m| m == strut) {
            metrics = Vec::new();
        }
        let box_fonts = crate::work::collect(
            work,
            itemization
                .boxes
                .iter()
                .map(|bx| shaper.metrics(styles[bx.style].font.font)),
        )
        .await;
        let has_edges = !itemization.edges.is_empty();
        let mut edge_width = if has_edges {
            crate::work::filled(work, (0., 0.), cells).await
        } else {
            Vec::new()
        };
        for e in &itemization.edges {
            charge!(work);
            let i = flow.index(e.byte);
            if e.start {
                if let Some(v) = edge_width.get_mut(i) {
                    v.0 += e.width
                }
            } else if i > 0 {
                edge_width[i - 1].1 += e.width
            }
        }
        fn prefix_table<T: Default>(cells: usize, needed: bool) -> Vec<T> {
            if !needed {
                return Vec::new();
            }
            let mut list = Vec::with_capacity(cells + 1);
            list.push(T::default());
            list
        }
        let mut prefix = prefix_table::<f64>(cells, true);
        let mut break_space_items: Vec<Range<usize>> = Vec::new();
        let mut edge_prefix = prefix_table::<f64>(cells, has_edges);
        let mut removed_edge_prefix = prefix_table::<f64>(cells, has_edges);
        let inline_trims =
            cells <= 1024 && !has_edges && !flow.has_place && !flow.has_paint_positions;
        let mut trim_end = prefix_table::<u32>(cells, !inline_trims);
        let mut trim_end_identity = true;
        let mut all_text_no_shy = true;
        let mut follows_space = false;
        for (i, &c) in flow.cells.iter().enumerate() {
            charge!(work);
            all_text_no_shy &= c.is_text() && c.ch() != '\u{ad}';
            let c_style = flow.style(i);
            let ew = if has_edges { edge_width[i] } else { (0., 0.) };
            if c.is_soft_hyphen()
                && settings.applies(PlaceRule::HyphenBeforeSpace)
                && whitespace::wraps(styles[c_style].white_space)
            {
                if let Some((end, following)) = hyphen::following(&flow, styles, &merged.levels, i)
                {
                    let at = runs.partition_point(|r| r.run.bytes.end <= c.byte());
                    let run = &runs[at].run;
                    let glyphs = accepted(
                        shaping::isolated_steps(
                            shaper,
                            &flow.text,
                            run,
                            &styles[c_style],
                            c.byte()..flow.byte(i + 1),
                            shaping::Edges {
                                hyphen: true,
                                ..Default::default()
                            },
                            work,
                        )
                        .await,
                        run.font,
                    );
                    let width = glyphs.glyphs.iter().map(|g| f64::from(g.advance)).sum();
                    spaced_hyphens.push(SpacedHyphen {
                        cell: i,
                        end,
                        following,
                        width,
                        glyphs,
                    });
                }
            }
            advances[i] += ew.0 + ew.1;
            if c.is_text() {
                if styles[c_style].white_space == WhiteSpace::BreakSpaces {
                    match break_space_items.last_mut() {
                        Some(run)
                            if run.end == i
                                && flow.cells[i - 1].is_text()
                                && flow.style(i - 1) == c_style
                                && merged.level(i - 1) == merged.level(i) =>
                        {
                            run.end += 1
                        }
                        _ => break_space_items.push(i..i + 1),
                    }
                }
                advances[i] += styles[c_style].letter_spacing.to_f64();
                if c.ch() == ' ' {
                    advances[i] += styles[c_style].word_spacing.to_f64()
                }
            }
            // A forced ending in the same text item terminates that item.
            // A separate forced ending leaves the space's soft break intact.
            if c.is_forced_break()
                && i > 0
                && flow.cells[i - 1].ch() == ' '
                && flow.same_text_item(i - 1, i)
            {
                if let Some(item) = break_space_items.last_mut().filter(|item| item.end == i) {
                    item.end += 1;
                }
            }
            prefix.push(prefix[i] + advances[i]);
            if !inline_trims {
                let trailing = whitespace::phase_two(styles[c_style].white_space);
                let space = matches!(c.ch(), ' ' | '\t');
                let after_space = c.is_empty_inline() && follows_space;
                let after_place =
                    trim_end[i] != 0 && flow.cells[trim_end[i] as usize - 1].is_place();
                let starts_hanging = space
                    && !after_place
                    && !follows_space
                    && trailing == whitespace::Trailing::Hang
                    && i > 0
                    && flow.cells[i - 1].is_undecorated_empty();
                follows_space = space || after_space;
                // A soft wrap can leave a removed space's edges or a following
                // empty box past the line end. Keep both in the painted advance.
                if has_edges {
                    let edge = ew.0 + ew.1;
                    edge_prefix.push(edge_prefix[i] + edge);
                    let removed = after_space && !c.is_closing_edge()
                        || c.ch() == ' ' && trailing == whitespace::Trailing::Remove;
                    removed_edge_prefix
                        .push(removed_edge_prefix[i] + if removed { edge } else { 0. });
                }
                let trim = (c.is_empty_inline()
                    && (after_space
                        || c.is_undecorated_empty()
                        || flow.cells.get(i + 1).is_some_and(|c| c.is_place())
                        || after_place
                        || !flow.source(i).is_empty()
                            && flow.opening_decorations_at(c.byte()).last() == Some(false)))
                    || (space && trailing != whitespace::Trailing::Keep)
                    || (ew == (0., 0.) && c.is_forced_break());
                let te = if starts_hanging {
                    i as u32
                } else if trim {
                    trim_end[i]
                } else {
                    (i + 1) as u32
                };
                trim_end_identity &= !trim;
                trim_end.push(te);
            }
        }
        let mut trim_start = Vec::new();
        if !inline_trims {
            if trim_end_identity {
                trim_end = Vec::new();
            }
            trim_start = crate::work::filled(work, 0u32, cells + 1).await;
            trim_start[cells] = cells as u32;
            let mut trim_start_identity = true;
            // Empty boxes and places do not turn leading spaces into text.
            // The line still measures the edges of each empty box.
            let mut next = None;
            for i in (0..cells).rev() {
                charge!(work);
                let c = flow.cells[i];
                // A break before a run of places must not scan the run again.
                if c.is_place() {
                    flow.cells[i].mark_separator(next);
                } else if !c.is_undecorated_empty() {
                    next = Some(c);
                }
                let ew = if has_edges { edge_width[i] } else { (0., 0.) };
                let space =
                    c.ch() == ' ' && whitespace::collapses(styles[flow.style(i)].white_space);
                let place = c.is_place() && settings.applies(PlaceRule::LeadingTrim);
                let ts = if (space || place) && ew == (0., 0.)
                    || c.is_empty_inline() && trim_start[i + 1] as usize > i + 1
                {
                    trim_start[i + 1]
                } else {
                    i as u32
                };
                trim_start_identity &= ts == i as u32;
                trim_start[i] = ts;
            }
            if trim_start_identity {
                trim_start = Vec::new();
            }
        }
        let shaper_caps = shaper.capabilities();
        let runs_contiguous_same_level = !runs.is_empty()
            && runs.first().is_some_and(|r| r.run.bytes.start == 0)
            && runs
                .last()
                .is_some_and(|r| r.run.bytes.end == flow.text.len())
            && runs.iter().enumerate().all(|(idx, cache)| {
                cache.run.level.0 == resolved_default_base
                    && (idx == 0 || runs[idx - 1].run.bytes.end == cache.run.bytes.start)
            });
        let simple_header = flow.cells.is_empty()
            || (shaper_caps.unsafe_to_break
                && shaper_caps.unsafe_to_concat
                && owned_styles.len() == 1
                && all_text_no_shy
                && resolved_default_base <= 1
                && (resolved_default_base == 0 || (0..cells).all(|i| merged.level(i) == Some(1)))
                && bases.is_empty()
                && itemization.boxes.is_empty()
                && tabs.is_empty()
                && edge_prefix.is_empty()
                && spaced_hyphens.is_empty()
                && !flow.has_place
                && !flow.has_paint_positions
                && shape_failure.is_none()
                && runs_contiguous_same_level
                && {
                    let style = &owned_styles[0];
                    style.vertical_align == VerticalAlign::Baseline
                        && style.white_space != WhiteSpace::BreakSpaces
                        && whitespace::phase_two(style.white_space) != whitespace::Trailing::Hang
                        && style.letter_spacing == LayoutUnit::ZERO
                        && style.word_spacing == LayoutUnit::ZERO
                        && style.text_align != TextAlign::Justify
                });
        let safe_at_byte = |byte: usize| {
            if let [cache] = runs.as_slice() {
                return safe_line_edge(cache, byte);
            }
            let r = runs.partition_point(|c| c.run.bytes.end <= byte);
            runs.get(r).is_none_or(|cache| safe_line_edge(cache, byte))
        };
        let check_break_safe = |byte: usize| {
            if runs.is_empty() {
                return true;
            }
            let end = flow.index(byte);
            let te = flow.trimmed_end(styles, &trim_end, end);
            let ts = flow.trimmed_start(styles, &trim_start, end);
            safe_at_byte(flow.byte(te)) && safe_at_byte(flow.byte(ts))
        };
        let start_safe = simple_header && (flow.cells.is_empty() || check_break_safe(0));
        let mut all_breaks_prefix_exact = start_safe && !has_joining_runs;
        let mut soft_breaks_prefix_exact = start_safe;
        for b in &breaks {
            charge!(work);
            if flow.cells.is_empty() || !soft_breaks_prefix_exact {
                break;
            }
            if b.kind != BreakKind::Emergency {
                soft_breaks_prefix_exact = check_break_safe(b.byte());
                all_breaks_prefix_exact &= soft_breaks_prefix_exact;
            } else if all_breaks_prefix_exact {
                all_breaks_prefix_exact = check_break_safe(b.byte());
            }
        }
        let edit = break_states.map(|break_states| {
            Box::new(EditState {
                checkpoints: core::mem::take(&mut merged.checkpoints),
                break_states,
                cluster_starts: cluster_starts.into_iter().map(|b| b as u32).collect(),
            })
        });
        merged.compact(false, bases.is_empty() && resolved_default_base == 0);
        let vertical_calc = settings.vertical_calc.clone();
        let rare = if bases.is_empty()
            && break_space_items.is_empty()
            && spaced_hyphens.is_empty()
            && tabs.is_empty()
            && edge_width.is_empty()
            && edge_prefix.is_empty()
            && removed_edge_prefix.is_empty()
            && box_fonts.is_empty()
            && word_segmentations.is_empty()
            && vertical_calc.is_empty()
        {
            None
        } else {
            Some(Box::new(prepared::RareData {
                bases,
                break_space_items,
                spaced_hyphens,
                tabs,
                edge_width,
                edge_prefix,
                removed_edge_prefix,
                box_fonts,
                word_segmentations,
                vertical_calc,
            }))
        };
        let estimated_heap_bytes = core::mem::size_of::<PreparedCore>()
            .saturating_add(flow.text.len())
            .saturating_add(flow.cells.capacity() * core::mem::size_of::<Cell>())
            .saturating_add(breaks.capacity() * core::mem::size_of::<BreakPoint>())
            .saturating_add(prefix.capacity() * core::mem::size_of::<f64>())
            .saturating_add((trim_start.capacity() + trim_end.capacity()) * 4)
            .saturating_add(runs.capacity() * core::mem::size_of::<CachedRun>())
            .saturating_add(itemization.runs.capacity() * core::mem::size_of::<itemize::Run>())
            .saturating_add(run_payload_bytes)
            .min(u32::MAX as usize) as u32;
        let core = alloc::rc::Rc::new(PreparedCore {
            #[cfg(test)]
            separator_reads: Default::default(),
            flow,
            styles: owned_styles,
            bidi: merged,
            breaks,
            itemization,
            runs,
            shape_failure,
            default_base: resolved_default_base,
            direction: settings.direction,
            joining: settings.joining,
            shaper_caps,
            all_breaks_prefix_exact,
            soft_breaks_prefix_exact,
            plain_prefix_header: simple_header,
            has_joining_runs,
            estimated_heap_bytes,
            tab_size: settings.tab_size,
            prefix,
            trim_end,
            trim_start,
            metrics,
            strut,
            rare,
            edit,
        });
        Ok(Self {
            core,
            settings,
            filter: BreakFilter::Layout,
        })
    }
}
