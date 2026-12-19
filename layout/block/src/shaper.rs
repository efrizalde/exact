//! Replay synchronous text requests from the job's delivered batch.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};
use core::{
    cell::{Cell, RefCell},
    ops::Range,
    task::Poll,
};
use exact_layout::no_std_collections::HashMap;
use exact_layout::*;

pub(crate) struct PreparationReply {
    node: NodeKey,
    releases: FragmentArena,
    outgoing: RefCell<Vec<(NodeKey, ShapeInput)>>,
    posted: Cell<bool>,
    answers: RefCell<VecDeque<ShapeResult>>,
}
impl PreparationReply {
    pub fn new(node: NodeKey, releases: FragmentArena) -> Self {
        Self {
            node,
            releases,
            outgoing: Default::default(),
            posted: Cell::new(false),
            answers: Default::default(),
        }
    }
    pub fn take_post(&self) -> Option<FrameStep> {
        self.posted
            .replace(false)
            .then(|| FrameStep::Shape(self.outgoing.take()))
    }
    pub fn receive(&self, results: &[ShapeResult]) -> bool {
        let mut answers = self.answers.borrow_mut();
        if answers.is_empty() {
            answers.reserve(results.len());
        }
        let start = answers.len();
        answers.extend(results.iter().skip(start).take(32).cloned());
        answers.len() == results.len()
    }
}

impl Drop for PreparationReply {
    fn drop(&mut self) {
        self.releases.retire_values(self.outgoing.take());
        self.releases.retire_values(self.answers.take());
    }
}

/// The glyphs of a reply copied out of the store in one call of `poll_shape`.
const GLYPHS_A_POLL: usize = 4096;

/// A reply as long as its run, on its way out of the store a part a poll: the paragraph
/// takes its run by value, and the store keeps the one the host delivered.
struct Copying {
    input: ShapeInput,
    from: Rc<ShapedRun>,
    glyphs: Vec<Glyph>,
    flags: [Option<BitSet>; 2],
}
impl Copying {
    fn new(input: ShapeInput, from: Rc<ShapedRun>) -> Self {
        let room = |flags: &Option<BitSet>| flags.as_ref().map(|f| Vec::with_capacity(f.len()));
        Self {
            input,
            glyphs: Vec::with_capacity(from.glyphs.len()),
            flags: [room(&from.unsafe_to_break), room(&from.unsafe_to_concat)],
            from,
        }
    }
    /// Copies one part; the run once it is whole.
    fn step(&mut self) -> Option<ShapedRun> {
        fn part<T: Copy>(to: &mut Vec<T>, from: &[T]) -> bool {
            let more = (from.len() - to.len()).min(GLYPHS_A_POLL);
            to.extend_from_slice(&from[to.len()..][..more]);
            to.len() == from.len()
        }
        let mut whole = part(&mut self.glyphs, &self.from.glyphs);
        let from = [&self.from.unsafe_to_break, &self.from.unsafe_to_concat];
        for (to, from) in self.flags.iter_mut().zip(from) {
            if let (Some(to), Some(from)) = (to, from) {
                whole &= part(to, from);
            }
        }
        let [unsafe_to_break, unsafe_to_concat] =
            whole.then(|| core::mem::take(&mut self.flags))?;
        Some(ShapedRun {
            glyphs: core::mem::take(&mut self.glyphs).into_boxed_slice(),
            font: self.from.font,
            unsafe_to_break,
            unsafe_to_concat,
        })
    }
}

/// The deterministic answer after a failed reply. Count the glyphs before reserving
/// their buffer so the final conversion to a boxed slice cannot resize it.
struct FailedRun {
    input: ShapeInput,
    shaper: DeterministicShaper,
    at: usize,
    count: usize,
    result: Option<ShapedRunBuilder>,
}

struct ShapedRunBuilder {
    glyphs: Vec<Glyph>,
    flags: [BitSet; 2],
}

impl FailedRun {
    fn new(input: ShapeInput, shaper: DeterministicShaper) -> Self {
        let at = input.target.start;
        Self {
            input,
            shaper,
            at,
            count: 0,
            result: None,
        }
    }

    fn step(&mut self) -> Poll<ShapedRun> {
        let text = self.input.paragraph.as_str();
        let target = &self.input.target;
        let Some(result) = &mut self.result else {
            let end = text.floor_char_boundary((self.at + FALLBACK_BYTES_PER_POLL).min(target.end));
            self.count += text[self.at..end].chars().count();
            self.at = end;
            if end == target.end {
                self.at = if self.input.level.0 % 2 == 0 {
                    target.start
                } else {
                    target.end
                };
                self.result = Some(ShapedRunBuilder {
                    glyphs: Vec::with_capacity(self.count),
                    flags: core::array::from_fn(|_| Vec::with_capacity(self.count)),
                });
            }
            return Poll::Pending;
        };
        let forward = self.input.level.0 % 2 == 0;
        let (start, end) = if forward {
            (
                self.at,
                text.floor_char_boundary((self.at + FALLBACK_BYTES_PER_POLL).min(target.end)),
            )
        } else {
            (
                text.ceil_char_boundary(
                    self.at
                        .saturating_sub(FALLBACK_BYTES_PER_POLL)
                        .max(target.start),
                ),
                self.at,
            )
        };
        let mut request = self.input.request();
        request.target = start..end;
        let part = self.shaper.shape(&request);
        result.glyphs.extend(part.glyphs);
        let flags = [part.unsafe_to_break, part.unsafe_to_concat];
        for (out, part) in result.flags.iter_mut().zip(flags) {
            out.extend(part.expect("deterministic shaping supplies safety flags"));
        }
        self.at = if forward { end } else { start };
        if result.glyphs.len() != self.count {
            return Poll::Pending;
        }
        let ShapedRunBuilder {
            glyphs,
            flags: [before, after],
        } = self.result.take().unwrap();
        Poll::Ready(ShapedRun {
            font: self.input.font,
            glyphs: glyphs.into_boxed_slice(),
            unsafe_to_break: Some(before),
            unsafe_to_concat: Some(after),
        })
    }
}

/// The bytes of a paragraph one poll compares with the text the shaper holds runs of.
const TEXT_A_POLL: usize = 1 << 16;

#[derive(Default)]
pub(crate) struct BatchShaper {
    /// The text the shaper's runs are of, and the bytes of a text shown after it that
    /// are found equal to it so far.
    text: Option<ShapeParagraph>,
    compared: usize,
    copying: Option<Box<Copying>>,
    failed: Option<Box<FailedRun>>,
    pub pending: VecDeque<ShapeInput>,
    pub preparation: Option<Rc<PreparationReply>>,
    ready: BTreeMap<ShapeInput, Option<ShapeResult>>,
    pub services: Option<Box<dyn Shaper>>,
    pub vertical_orientation: Option<TextOrientation>,
    pub undefined_metrics: bool,
    pub releases: Option<FragmentArena>,
    em: HashMap<FontId, f32>,
    metrics: HashMap<FontId, FontMetrics>,
    revision: u64,
}
impl BatchShaper {
    pub fn configure(
        &mut self,
        styles: &[TextStyle],
        at: usize,
        env: EnvRevision,
        epoch: Epoch,
    ) -> usize {
        if at == 0 {
            self.revision = env.0.rotate_left(29) ^ epoch.0;
        }
        let end = (at + 32).min(styles.len());
        for s in &styles[at..end] {
            self.em.insert(s.font.font, s.font.size);
            self.revision = self.revision.rotate_left(7)
                ^ u64::from(s.font.size.to_bits())
                ^ u64::from(s.font.weight);
        }
        end
    }
    fn deterministic(&self, font: FontId) -> DeterministicShaper {
        DeterministicShaper {
            em: self.em.get(&font).copied().unwrap_or(16.),
        }
    }
    fn answer(&mut self, input: ShapeInput, result: ShapeResult) {
        if let Ok(run) = &result {
            let size = self.em.get(&input.font).copied().unwrap_or(16.);
            self.em.entry(run.font).or_insert(size);
        }
        *self.ready.get_mut(&input).expect("requested run") = Some(result);
    }
    pub fn deliver(&mut self, runs: &[ShapeResult]) {
        assert_eq!(self.pending.len(), runs.len());
        for run in runs {
            let input = self.pending.pop_front().unwrap();
            self.answer(input, run.clone());
        }
    }
    pub fn batch(&self, node: NodeKey) -> FrameStep {
        FrameStep::Shape(self.pending.iter().cloned().map(|r| (node, r)).collect())
    }
    fn input(&self, r: &ShapeRequest<'_>) -> ShapeInput {
        ShapeInput {
            paragraph: r
                .shared
                .filter(|p| core::ptr::eq(p.as_str(), r.paragraph))
                .cloned()
                .unwrap_or_else(|| r.paragraph.into()),
            target: r.target.clone(),
            context: r.context.clone(),
            font: r.font,
            features: r.features,
            level: r.level,
            script: r.script,
            lang: r.lang,
            metric_revision: self.revision,
        }
    }
    fn queue(&mut self, input: ShapeInput) {
        if let alloc::collections::btree_map::Entry::Vacant(slot) = self.ready.entry(input.clone())
        {
            slot.insert(None);
            if let Some(io) = &self.preparation {
                io.outgoing.borrow_mut().push((io.node, input.clone()));
            }
            self.pending.push_back(input);
        }
    }
}
impl Drop for BatchShaper {
    fn drop(&mut self) {
        if let Some(arena) = &self.releases {
            arena.retire_values(core::mem::take(&mut self.ready));
            arena.retire_values(core::mem::take(&mut self.pending));
        }
    }
}
impl CollectShapes for BatchShaper {
    fn reserve(&mut self, runs: usize) {
        self.pending.reserve(runs);
        self.preparation
            .as_ref()
            .unwrap()
            .outgoing
            .borrow_mut()
            .reserve(runs);
    }
    fn collect(&mut self, r: &ShapeRequest<'_>) {
        self.queue(self.input(r));
    }
    fn poll_batch(&mut self) -> Poll<()> {
        let io = self.preparation.as_ref().unwrap().clone();
        if !io.outgoing.borrow().is_empty() {
            io.posted.set(true);
            return Poll::Pending;
        }
        let mut answers = io.answers.borrow_mut();
        for _ in 0..32 {
            let Some(answer) = answers.pop_front() else {
                break;
            };
            let input = self.pending.pop_front().unwrap();
            self.answer(input, answer);
        }
        if self.pending.is_empty() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}
impl Shaper for BatchShaper {
    fn collector(&mut self) -> Option<&mut dyn CollectShapes> {
        Some(self)
    }
    fn poll_text(&mut self, shown: &ShapeParagraph) -> Poll<Option<ShapeParagraph>> {
        let held = self.text.get_or_insert_with(|| shown.clone());
        let (new, old) = (shown.as_bytes(), held.as_bytes());
        let end = (self.compared + TEXT_A_POLL).min(new.len());
        let from = self.compared.min(end);
        let equal = held.ptr_eq(shown)
            || held.hash() == shown.hash()
                && new.len() == old.len()
                && new[from..end] == old[from..end];
        if equal && end < new.len() && !held.ptr_eq(shown) {
            self.compared = end;
            return Poll::Pending;
        }
        self.compared = 0;
        if equal {
            return Poll::Ready(Some(held.clone()));
        }
        // Another text: the runs asked for from here on are of this one.
        self.text = Some(shown.clone());
        Poll::Ready(None)
    }
    fn poll_shape(&mut self, r: &ShapeRequest<'_>) -> Poll<ShapedRun> {
        if !self.pending.is_empty()
            && (self.preparation.is_none() || self.poll_batch().is_pending())
        {
            return Poll::Pending;
        }
        let input = self.input(r);
        if let Some(failed) = &mut self.failed {
            debug_assert!(
                failed.input == input,
                "poll_shape before the failed run is finished"
            );
            let poll = failed.step();
            if poll.is_ready() {
                self.failed = None;
            }
            return poll;
        }
        if input.target.len() > FALLBACK_BYTES_PER_POLL
            && matches!(self.ready.get(&input), Some(Some(Err(_))))
        {
            let shaper = self.deterministic(input.font);
            self.failed = Some(Box::new(FailedRun::new(input, shaper)));
            return Poll::Pending;
        }
        if self.copying.as_ref().is_some_and(|c| c.input != input) {
            self.copying = None;
        }
        if self.copying.is_none() {
            if let Some(Some(Ok(run))) = self.ready.get(&input) {
                if run.glyphs.len() > GLYPHS_A_POLL {
                    self.copying = Some(Box::new(Copying::new(input, run.clone())));
                    return Poll::Pending;
                }
            }
        }
        if let Some(copying) = &mut self.copying {
            let Some(run) = copying.step() else {
                return Poll::Pending;
            };
            self.copying = None;
            return Poll::Ready(run);
        }
        let run = self.shape(r);
        if self.pending.is_empty() {
            Poll::Ready(run)
        } else {
            if let Some(io) = &self.preparation {
                io.posted.set(true);
            }
            Poll::Pending
        }
    }

    fn shape(&mut self, r: &ShapeRequest<'_>) -> ShapedRun {
        let input = self.input(r);
        match self.ready.get(&input) {
            Some(Some(Ok(run))) => return (**run).clone(),
            Some(Some(Err(_))) => {}
            _ => {
                self.queue(input);
                return ShapedRun {
                    font: r.font,
                    glyphs: Box::default(),
                    unsafe_to_break: None,
                    unsafe_to_concat: None,
                };
            }
        }
        self.deterministic(r.font).shape(r)
    }
    fn metrics(&mut self, font: FontId) -> FontMetrics {
        if let Some(&metrics) = self.metrics.get(&font) {
            return metrics;
        }
        let mut metrics = if let Some(host) = &mut self.services {
            host.metrics(font)
        } else {
            self.deterministic(font).metrics(font)
        };
        if metrics.ascent.is_nan() || metrics.descent.is_nan() {
            // The synchronous metrics callback cannot return a refusal.
            self.undefined_metrics = true;
        } else if let Some(orientation) = self.vertical_orientation {
            // Chrome rounds ties down for each face metric. A central
            // baseline leaves the extra pixel of an odd height on the right.
            let pixels = |n: f32| {
                let whole = n as u32;
                whole.saturating_add(u32::from(n - whole as f32 > 0.5))
            };
            let mut over = pixels(metrics.ascent);
            let mut under = pixels(metrics.descent);
            if orientation == TextOrientation::Mixed {
                let height = over.saturating_add(under);
                over = height.div_ceil(2);
                under = height / 2;
            }
            metrics.ascent = over as f32;
            metrics.descent = under as f32;
        }
        self.metrics.insert(font, metrics);
        metrics
    }
    fn fallback(
        &mut self,
        text: &str,
        style: &FontStyle,
        lang: Lang,
    ) -> Vec<(Range<usize>, FontId)> {
        if let Some(host) = &mut self.services {
            return host.fallback(text, style, lang);
        }
        vec![(0..text.len(), style.font)]
    }
    fn fallback_is_edit_local(&self) -> bool {
        self.services
            .as_ref()
            .is_none_or(|host| host.fallback_is_edit_local())
    }
    fn fallback_window_limit(&self) -> usize {
        self.services.as_ref().map_or(usize::MAX, |host| {
            host.fallback_window_limit().min(FALLBACK_BYTES_PER_POLL)
        })
    }
    fn fallback_window(
        &mut self,
        text: &str,
        target: Range<usize>,
        style: &FontStyle,
        lang: Lang,
    ) -> Vec<(Range<usize>, FontId)> {
        debug_assert!(target.len() <= self.fallback_window_limit());
        match &mut self.services {
            Some(host) => host.fallback_window(text, target, style, lang),
            None => vec![(0..target.len(), style.font)],
        }
    }
    fn word_boundaries(&mut self, text: &str, lang: Lang) -> Option<Segmentation> {
        self.services
            .as_mut()
            .and_then(|h| h.word_boundaries(text, lang))
    }
    fn capabilities(&self) -> ShaperCapabilities {
        if let Some(host) = &self.services {
            return host.capabilities();
        }
        ShaperCapabilities {
            range_in_context: true,
            unsafe_to_break: true,
            unsafe_to_concat: true,
        }
    }
}

#[cfg(test)]
mod tests;
