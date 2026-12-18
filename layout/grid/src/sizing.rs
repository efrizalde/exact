#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{repeat::RepeatPlan, style::ContentAlign, tracks::*};
use alloc::collections::BTreeMap;
use core::ops::Range;
use exact_layout::*;

type GroupKey = (bool, usize);
type Group = Vec<(Range<usize>, Contribution)>;

enum Phase {
    Initialize,
    Collect,
    BaselineContributions,
    BeginGroup,
    Intrinsic,
    Commit,
    Summarize,
    Maximize,
    Flex,
    IntrinsicFlex,
    Expand,
    Align,
    Done,
}

#[derive(Clone, Copy, Default)]
struct Fraction {
    numerator: i64,
    denominator: i128,
}

impl Fraction {
    fn new(numerator: i64, denominator: i128) -> Self {
        Self {
            numerator,
            denominator,
        }
    }

    fn include(&mut self, other: Self) {
        if i128::from(other.numerator) * self.denominator
            > i128::from(self.numerator) * other.denominator
        {
            *self = other;
        }
    }
}

struct FindFr {
    range: Range<usize>,
    index: usize,
    remaining: i64,
    weights: i128,
    fraction: Option<Fraction>,
    nonzero_flex: Vec<usize>,
    changed: bool,
}

impl FindFr {
    fn new(range: Range<usize>, target: i64, gaps: i64) -> Self {
        let remaining = target - gaps;
        Self {
            index: range.start,
            range,
            remaining,
            weights: 0,
            fraction: None,
            nonzero_flex: Vec::new(),
            changed: false,
        }
    }

    fn add_weight(&mut self, delta: i128, definite: bool) {
        self.weights = if definite {
            add_fr_weight(self.weights, delta)
        } else {
            self.weights + delta
        };
    }

    fn step(&mut self, tracks: &mut [Track], definite: bool) -> Option<Fraction> {
        if let Some(fraction) = self.fraction {
            if self.index == self.nonzero_flex.len() {
                if !self.changed {
                    return Some(fraction);
                }
                if self.weights == 0 || self.remaining <= 0 {
                    return Some(Fraction::new(0, ONE_FR));
                }
                self.fraction = Some(Fraction::new(self.remaining, self.weights.max(ONE_FR)));
                self.index = 0;
                self.changed = false;
                return None;
            }
            let track_index = self.nonzero_flex[self.index];
            self.index += 1;
            let track = &mut tracks[track_index];
            let weight = track.weight();
            let base = i64::from(track.base.raw());
            if !track.fr_frozen
                && i128::from(base) * fraction.denominator > i128::from(fraction.numerator) * weight
            {
                track.fr_frozen = true;
                self.remaining -= base;
                self.add_weight(-weight, definite);
                self.changed = true;
            }
            return None;
        }
        if self.index == self.range.end {
            if self.weights == 0 || self.remaining <= 0 {
                return Some(Fraction::new(0, ONE_FR));
            }
            let fraction = Fraction::new(self.remaining, self.weights.max(ONE_FR));
            if self.nonzero_flex.is_empty() {
                return Some(fraction);
            }
            self.fraction = Some(fraction);
            self.index = 0;
            self.changed = false;
            return None;
        }
        let index = self.index;
        self.index += 1;
        let track = &mut tracks[index];
        let weight = track.weight();
        let base = i64::from(track.base.raw());
        if weight != 0 {
            // Overlapping intrinsic spans start independent freeze searches.
            track.fr_frozen = false;
            self.add_weight(weight, definite);
            if base > 0 {
                self.nonzero_flex.push(index);
            }
        } else {
            self.remaining -= base;
        }
        None
    }
}

#[inline]
fn merge_single(dst: &mut Contribution, src: Contribution) {
    dst.minimum = dst.minimum.max(src.minimum);
    dst.authored_minimum = dst.authored_minimum.max(src.authored_minimum);
    dst.explicit_minimum = dst.explicit_minimum.max(src.explicit_minimum);
    dst.min_content = dst.min_content.max(src.min_content);
    dst.max_content = dst.max_content.max(src.max_content);
}

pub(crate) enum Progress {
    Refused(LayoutRefusal),
    Continue,
    Initialized,
    Collect(usize),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContributionNeed {
    None,
    MinOnly,
    Full,
}

#[derive(Clone, Copy, Default)]
struct TrackPrefix {
    intrinsic: usize,
    full_content: usize,
    flexible: usize,
    unfixed_max: usize,
    fixed_max: i64,
}

const FLAG_MIN_AUTO: u8 = 1 << 0;
const FLAG_MIN_MIN_CONTENT: u8 = 1 << 1;
const FLAG_MIN_MAX_CONTENT: u8 = 1 << 2;
const FLAG_MAX_MIN_CONTENT: u8 = 1 << 3;
const FLAG_MAX_AUTO_FIT_MAX: u8 = 1 << 4;

pub(crate) struct AxisSizing {
    phase: Phase,
    first: i64,
    count: usize,
    pub tracks: Vec<Track>,
    track_flags: u8,
    // Resolve span bounds from their endpoints, without walking the tracks.
    counts: Vec<TrackPrefix>,
    single_nonflex: Group,
    single_flex: Group,
    span_groups: Vec<(GroupKey, Group)>,
    groups_sorted: bool,
    single_nonflex_slot: Vec<u32>,
    single_flex_slot: Vec<u32>,
    single_flex_item_slot: Vec<u32>,
    has_spanning_flex: bool,
    baselines: Vec<(usize, Contribution)>,
    baseline_groups: Vec<[LayoutUnit; 2]>,
    group_key: GroupKey,
    group_serial: usize,
    group: Group,
    group_index: usize,
    intrinsic_stage: IntrinsicStage,
    spread: Option<Spread>,
    planned: PlannedTracks,
    flex_items: Vec<(Range<usize>, LayoutUnit)>,
    find_fr: Option<FindFr>,
    fraction: Fraction,
    fr_remainder: FrRemainder,
    index: usize,
    base_sum: LayoutSum,
    growth_count: usize,
    next_growth_count: usize,
    auto_count: usize,
    free: i64,
    distributed: i64,
    prefix: i128,
    grown: i64,
    offset: i64,
    pub gap: LayoutUnit,
    basis: Option<LayoutUnit>,
    min: LayoutUnit,
    max: LayoutUnit,
    min_content: bool,
    align: ContentAlign,
    pub ratio_minimum: bool,
    pub intrinsic_bounds: [bool; 2],
    pub fit_range: Option<Range<i64>>,
    covered: i64,
    active_count: usize,
    active_index: usize,
    gap_count: usize,
    pub inner: LayoutUnit,
    pub cyclic_percentages: bool,
    pub used_by_columns: bool,
}

impl AxisSizing {
    pub fn new(
        bounds: Range<i64>,
        gap: LayoutUnit,
        basis: Option<LayoutUnit>,
        limits: [LayoutUnit; 2],
        min_content: bool,
        align: ContentAlign,
    ) -> Self {
        let count = (bounds.end - bounds.start) as usize;
        Self {
            phase: Phase::Initialize,
            first: bounds.start,
            count,
            tracks: Vec::with_capacity(count),
            track_flags: 0,
            counts: Vec::with_capacity(count + 1),
            single_nonflex: Vec::new(),
            single_flex: Vec::new(),
            span_groups: Vec::new(),
            groups_sorted: false,
            single_nonflex_slot: Vec::new(),
            single_flex_slot: Vec::new(),
            single_flex_item_slot: Vec::new(),
            has_spanning_flex: false,
            baselines: Vec::new(),
            baseline_groups: Vec::new(),
            group_key: (false, 0),
            group_serial: 0,
            group: Vec::new(),
            group_index: 0,
            intrinsic_stage: IntrinsicStage::Minimum,
            spread: None,
            planned: PlannedTracks::default(),
            flex_items: Vec::new(),
            find_fr: None,
            fraction: Fraction::new(0, ONE_FR),
            fr_remainder: FrRemainder::default(),
            index: 0,
            base_sum: LayoutSum::ZERO,
            growth_count: 0,
            next_growth_count: 0,
            auto_count: 0,
            free: 0,
            distributed: 0,
            prefix: 0,
            grown: 0,
            offset: 0,
            gap,
            basis,
            min: limits[0],
            max: limits[1],
            min_content,
            align,
            inner: LayoutUnit::ZERO,
            ratio_minimum: false,
            intrinsic_bounds: [false; 2],
            fit_range: None,
            covered: 0,
            active_count: 0,
            active_index: 0,
            gap_count: 0,
            cyclic_percentages: false,
            used_by_columns: false,
        }
    }

    // A definite grid can size a flexible track without measuring its
    // items. The track still excludes cyclic baselines (CSS Grid 2 §11.5).
    pub fn intrinsic_or_flexible(&self, span: &Range<usize>) -> bool {
        let start = self.counts[span.start];
        let end = self.counts[span.end];
        start.intrinsic != end.intrinsic || start.flexible != end.flexible
    }

    pub fn prepared_for(&self, basis: Option<LayoutUnit>) -> bool {
        self.basis == basis && matches!(self.phase, Phase::Collect | Phase::Summarize)
    }

    pub fn fixed_maximum(&self, span: &Range<usize>) -> Option<LayoutUnit> {
        let start = self.counts[span.start];
        let end = self.counts[span.end];
        let gaps = span.len().saturating_sub(1) as i64 * i64::from(self.gap.raw());
        (start.unfixed_max == end.unfixed_max).then(|| unit(end.fixed_max - start.fixed_max + gaps))
    }

    pub fn depends_on_resolved_size(&self) -> bool {
        self.basis.is_none() && (self.cyclic_percentages || self.counts[self.count].flexible > 0)
    }

    pub fn contribution_need(&self, span: &Range<usize>) -> ContributionNeed {
        let start = self.counts[span.start];
        let end = self.counts[span.end];
        if start.intrinsic == end.intrinsic {
            ContributionNeed::None
        } else if start.full_content == end.full_content {
            ContributionNeed::MinOnly
        } else {
            ContributionNeed::Full
        }
    }

    pub fn contribution(&mut self, span: Range<usize>, mut contribution: Contribution) {
        if let Some((end, [distance, _])) = contribution.baseline {
            if self.baseline_groups.is_empty() {
                self.baseline_groups
                    .resize(self.count, [LayoutUnit::MIN; 2]);
            }
            let shared = &mut self.baseline_groups[span.start][usize::from(end)];
            *shared = (*shared).max(distance);
            self.baselines.push((span.start, contribution));
            return;
        }
        let start = self.counts[span.start];
        let end = self.counts[span.end];
        let flexible = start.flexible != end.flexible;
        if let Some(max) = self
            .fixed_maximum(&span)
            .filter(|_| contribution.cap_automatic_minimum)
        {
            // CSS Grid §6.6 limits automatic minima by the maximum of the
            // spanned tracks and intervening gaps. Authored minima still win.
            contribution.fixed_max = Some(max);
            contribution.minimum = contribution
                .minimum
                .min(max)
                .max(contribution.authored_minimum);
        }
        let single = span.len() == 1;
        if flexible && !self.min_content && self.basis.is_none() {
            if single {
                if self.single_flex_item_slot.is_empty() {
                    self.single_flex_item_slot.resize(self.count, u32::MAX);
                }
                let slot = &mut self.single_flex_item_slot[span.start];
                if *slot == u32::MAX {
                    *slot = self.flex_items.len() as u32;
                    self.flex_items
                        .push((span.clone(), contribution.max_content));
                } else {
                    let entry = &mut self.flex_items[*slot as usize].1;
                    *entry = (*entry).max(contribution.max_content);
                }
            } else {
                self.flex_items
                    .push((span.clone(), contribution.max_content));
            }
        }
        if single && !flexible {
            if self.basis.is_none() && !self.min_content {
                // Under a min-content constraint an auto track takes just
                // the minimum. Otherwise cap each item before merging them.
                let cap = match self.tracks[span.start].max {
                    Breadth::Fit(size) | Breadth::Fixed(size) => size,
                    _ => LayoutUnit::MAX,
                };
                contribution.minimum = contribution.min_content.min(cap).max(contribution.minimum);
            }
            if self.single_nonflex_slot.is_empty() {
                self.single_nonflex_slot.resize(self.count, u32::MAX);
            }
            let slot = &mut self.single_nonflex_slot[span.start];
            if *slot == u32::MAX {
                *slot = self.single_nonflex.len() as u32;
                self.single_nonflex.push((span, contribution));
            } else {
                merge_single(&mut self.single_nonflex[*slot as usize].1, contribution);
            }
            return;
        }
        if flexible {
            if single {
                if self.single_flex_slot.is_empty() {
                    self.single_flex_slot.resize(self.count, u32::MAX);
                }
                let slot = &mut self.single_flex_slot[span.start];
                if *slot == u32::MAX {
                    *slot = self.single_flex.len() as u32;
                    self.single_flex.push((span, contribution));
                } else {
                    merge_single(&mut self.single_flex[*slot as usize].1, contribution);
                }
                return;
            }
            self.has_spanning_flex = true;
            self.single_flex.push((span, contribution));
            return;
        }
        let key = (false, span.len());
        if let Some((_, g)) = self.span_groups.iter_mut().find(|(k, _)| *k == key) {
            if self.count > crate::MAX_GRID_TRACKS as usize {
                if let Some((_, existing)) = g.iter_mut().rev().take(4).find(|(r, _)| *r == span) {
                    merge_single(existing, contribution);
                    return;
                }
            }
            g.push((span, contribution));
        } else {
            self.span_groups.push((key, vec![(span, contribution)]));
        }
    }

    pub fn reviewed_basis(&self) -> Option<LayoutUnit> {
        (self.depends_on_resolved_size() || self.basis.is_none() && self.used_by_columns)
            .then_some(self.inner)
    }

    pub fn needs_definite_pass(&self) -> bool {
        self.reviewed_basis().is_some()
            && (self.cyclic_percentages || unit(self.total()) != self.inner)
    }

    pub fn area(&self, range: Range<usize>) -> (i64, LayoutUnit) {
        let start = self.tracks[range.start].start;
        let last = &self.tracks[range.end - 1];
        (start, unit(last.start - start + i64::from(last.base.raw())))
    }

    /// The aligned start of the first track and end of the last, in raw units.
    pub fn track_span(&self) -> Option<[i64; 2]> {
        let first = self.tracks.first()?;
        let last = self.tracks.last()?;
        Some([first.start, last.start + i64::from(last.base.raw())])
    }

    pub fn positioned_edge(&self, line: i64, start: bool) -> Option<LayoutUnit> {
        let index = usize::try_from(line - self.first).ok()?;
        let end = |track: &Track| track.start + i64::from(track.base.raw());
        let offset = if start {
            self.tracks
                .get(index)
                .map(|track| track.start)
                .or_else(|| self.tracks.last().map(end))
        } else {
            match index.checked_sub(1) {
                Some(track) => self.tracks.get(track).map(end),
                None => self.tracks.first().map(|track| track.start),
            }
        };
        offset.map(unit)
    }

    fn gap_sum(&self) -> i64 {
        i64::from(self.gap.raw()) * self.gap_count as i64
    }

    fn total(&self) -> i64 {
        self.base_sum.raw() + self.gap_sum()
    }

    pub fn step(
        &mut self,
        ctx: &StepContext<'_>,
        axis: usize,
        item_count: usize,
        repeat: &RepeatPlan,
        coverage: Option<&BTreeMap<i64, i64>>,
        #[cfg(debug_assertions)] budget: &mut Budget,
    ) -> Progress {
        match self.phase {
            Phase::Initialize => {
                if self.counts.is_empty() {
                    self.counts.push(TrackPrefix::default());
                }
                if self.index == self.count {
                    self.index = 0;
                    self.phase = if self.counts[self.count].intrinsic == 0 {
                        Phase::Summarize
                    } else {
                        Phase::Collect
                    };
                    return Progress::Initialized;
                }
                let style = ctx.tree.style(ctx.node);
                let shared = [&style.grid.columns, &style.grid.rows][axis];
                let index = self.first + self.index as i64;
                if let Some(coverage) = coverage {
                    self.covered += coverage.get(&index).copied().unwrap_or_default();
                }
                let explicit = repeat.track(
                    index,
                    shared,
                    style.grid_container.auto_repeat[axis].as_ref(),
                );
                let track = Track::new(
                    index,
                    (repeat.count(shared.len()), explicit),
                    &style.grid_container.auto_tracks[axis],
                    self.basis,
                    ctx.tree.calc_table(),
                );
                let (mut track, mut cyclic_percentage) = match track {
                    Ok(track) => track,
                    Err(error) => return Progress::Refused(LayoutRefusal::InvalidLength(error)),
                };
                if self.covered == 0 && self.fit_range.as_ref().is_some_and(|r| r.contains(&index))
                {
                    track = Track::collapsed();
                    cyclic_percentage = false;
                } else {
                    self.gap_count += usize::from(self.active_count > 0);
                    self.active_count += 1;
                }
                self.cyclic_percentages |= cyclic_percentage;
                let mut prefix = self.counts[self.index];
                let no_content = matches!(track.min, Breadth::Fixed(_))
                    && (matches!(track.max, Breadth::Fixed(_))
                        || (self.basis.is_some() && matches!(track.max, Breadth::Flex(_))));
                let min_only = self.basis.is_some()
                    && track.min == Breadth::Auto
                    && matches!(track.max, Breadth::Fixed(_) | Breadth::Flex(_));
                prefix.intrinsic += usize::from(!no_content);
                prefix.full_content += usize::from(!no_content && !min_only);
                prefix.flexible += usize::from(matches!(track.max, Breadth::Flex(_)));
                if let Breadth::Fixed(_) = track.max {
                    prefix.fixed_max += i64::from(track.limit().raw());
                } else {
                    prefix.unfixed_max += 1;
                }
                match track.min {
                    Breadth::Auto => self.track_flags |= FLAG_MIN_AUTO,
                    Breadth::MinContent => self.track_flags |= FLAG_MIN_MIN_CONTENT,
                    Breadth::MaxContent => self.track_flags |= FLAG_MIN_MAX_CONTENT,
                    _ => {}
                }
                match track.max {
                    Breadth::MinContent => self.track_flags |= FLAG_MAX_MIN_CONTENT,
                    Breadth::Auto | Breadth::MaxContent | Breadth::Fit(_) => {
                        self.track_flags |= FLAG_MAX_AUTO_FIT_MAX;
                    }
                    _ => {}
                }
                self.counts.push(prefix);
                self.tracks.push(track);
                self.index += 1;
            }
            Phase::Collect => {
                if self.index < item_count {
                    let index = self.index;
                    self.index += 1;
                    return Progress::Collect(index);
                }
                self.phase = Phase::BaselineContributions;
            }
            Phase::BaselineContributions => {
                if let Some((track, mut item)) = self.baselines.pop() {
                    // CSS Grid 2 §12.5 applies the baseline adjustment before
                    // capping a content-based automatic minimum.
                    let (end, [min_distance, max_distance]) = item.baseline.take().unwrap();
                    let shared = self.baseline_groups[track][usize::from(end)];
                    let shim = shared - min_distance;
                    if item.specified_size || item.cap_automatic_minimum {
                        item.minimum = item.minimum + shim;
                        item.authored_minimum = item.authored_minimum + shim;
                        item.explicit_minimum = item.explicit_minimum + shim;
                    }
                    item.min_content = item.min_content + shim;
                    item.max_content = item.max_content + (shared - max_distance);
                    self.contribution(track..track + 1, item);
                } else {
                    self.phase = Phase::BeginGroup;
                }
            }
            Phase::BeginGroup => {
                if !self.groups_sorted {
                    self.groups_sorted = true;
                    if self.span_groups.len() > 1 {
                        self.span_groups.sort_unstable_by(|a, b| b.0.cmp(&a.0));
                    }
                }
                let next = if !self.single_nonflex.is_empty() {
                    Some(((false, 1), core::mem::take(&mut self.single_nonflex)))
                } else if let Some(entry) = self.span_groups.pop() {
                    Some(entry)
                } else if !self.single_flex.is_empty() {
                    Some(((true, 0), core::mem::take(&mut self.single_flex)))
                } else {
                    None
                };
                if let Some((key, group)) = next {
                    self.group_key = key;
                    self.group_serial += 1;
                    self.group = group;
                    self.group_index = 0;
                    self.intrinsic_stage = IntrinsicStage::Minimum;
                    self.advance_to_active_stage();
                } else {
                    self.index = 0;
                    self.phase = Phase::Summarize;
                }
            }
            Phase::Intrinsic => {
                if let Some(spread) = &mut self.spread {
                    self.planned.ensure_len(self.count);
                    if spread.step(
                        &self.tracks,
                        &mut self.planned,
                        #[cfg(debug_assertions)]
                        budget,
                    ) {
                        self.spread = None;
                    }
                } else if let Some((range, c)) = self.group.get(self.group_index) {
                    self.group_index += 1;
                    let flexible = self.group_key.0;
                    let spanning = range.len() > 1;
                    let target = self.intrinsic_stage.value(
                        *c,
                        self.basis.is_none(),
                        self.basis.is_none() && !self.min_content,
                        spanning,
                        flexible,
                    );
                    if !spanning && !(flexible && self.has_spanning_flex) {
                        let index = range.start;
                        if self.intrinsic_stage.grows_base() {
                            self.intrinsic_stage.apply_single_track_base(
                                &mut self.tracks[index],
                                target,
                                flexible,
                            );
                        } else if let Some(limit) = self.intrinsic_stage.single_track_limit(
                            &self.tracks[index],
                            target,
                            flexible,
                        ) {
                            #[cfg(debug_assertions)]
                            {
                                budget.layout_work.grid_limit_tracks += 1;
                            }
                            self.intrinsic_stage.apply(
                                &mut self.tracks[index],
                                limit,
                                self.group_serial,
                            );
                        }
                        return Progress::Continue;
                    }
                    if target > LayoutUnit::ZERO
                        || (!flexible && !self.intrinsic_stage.grows_base())
                    {
                        self.spread = Some(Spread::new(
                            range.clone(),
                            self.intrinsic_stage,
                            target,
                            self.gap,
                            flexible,
                            self.group_serial,
                        ));
                    }
                } else if self.planned.is_empty() {
                    self.next_intrinsic_stage();
                } else {
                    self.phase = Phase::Commit;
                }
            }
            Phase::Commit => {
                if let Some((index, increase)) = self.planned.pop() {
                    self.intrinsic_stage.apply(
                        &mut self.tracks[index],
                        increase,
                        self.group_serial,
                    );
                } else {
                    self.next_intrinsic_stage();
                }
            }
            Phase::Summarize => self.summarize(),
            Phase::Maximize => self.maximize(),
            Phase::Flex => self.flex(),
            Phase::IntrinsicFlex => self.intrinsic_flex(),
            Phase::Expand => self.expand(),
            Phase::Align => {
                if self.index == self.count {
                    self.phase = Phase::Done;
                    return Progress::Done;
                }
                self.position();
            }
            Phase::Done => return Progress::Done,
        }
        Progress::Continue
    }

    fn stage_has_work(&self, stage: IntrinsicStage) -> bool {
        let (flexible, span_len) = self.group_key;
        let may_span = span_len > 1 || flexible;
        let f = self.track_flags;
        match stage {
            IntrinsicStage::Minimum => {
                (f & FLAG_MIN_AUTO) != 0
                    || (may_span && (f & (FLAG_MIN_MIN_CONTENT | FLAG_MIN_MAX_CONTENT)) != 0)
            }
            IntrinsicStage::MinContent => (f & (FLAG_MIN_MIN_CONTENT | FLAG_MIN_MAX_CONTENT)) != 0,
            IntrinsicStage::MaxAuto => {
                !flexible
                    && span_len > 1
                    && self.basis.is_none()
                    && !self.min_content
                    && (f & (FLAG_MIN_AUTO | FLAG_MIN_MAX_CONTENT)) != 0
            }
            IntrinsicStage::MaxContent => (f & FLAG_MIN_MAX_CONTENT) != 0,
            IntrinsicStage::MinLimit => {
                !flexible
                    && ((f & FLAG_MAX_MIN_CONTENT) != 0
                        || (span_len > 1 && (f & FLAG_MAX_AUTO_FIT_MAX) != 0))
            }
            IntrinsicStage::MaxLimit => !flexible && (f & FLAG_MAX_AUTO_FIT_MAX) != 0,
        }
    }

    fn advance_to_active_stage(&mut self) {
        while !self.stage_has_work(self.intrinsic_stage) {
            if let Some(next) = self.intrinsic_stage.next() {
                self.intrinsic_stage = next;
            } else {
                self.phase = Phase::BeginGroup;
                return;
            }
        }
        self.group_index = 0;
        self.phase = Phase::Intrinsic;
    }

    fn next_intrinsic_stage(&mut self) {
        if let Some(stage) = self.intrinsic_stage.next() {
            self.intrinsic_stage = stage;
            self.advance_to_active_stage();
        } else {
            self.phase = Phase::BeginGroup;
        }
    }

    fn summarize(&mut self) {
        if let Some(t) = self.tracks.get_mut(self.index) {
            if self.basis.is_none() && !self.min_content {
                t.base = t.limit();
            }
            self.base_sum = self.base_sum.add_unit(t.base);
            self.growth_count += usize::from(t.limit() > t.base);
            self.auto_count += usize::from(t.max == Breadth::Auto);
            if t.weight() > 0 {
                self.fraction.include(Fraction::new(
                    i64::from(t.base.raw()),
                    t.weight().max(ONE_FR),
                ));
            }
            self.index += 1;
            return;
        }
        self.free = self
            .basis
            .map_or(0, |basis| (i64::from(basis.raw()) - self.total()).max(0));
        self.index = 0;
        self.phase = Phase::Maximize;
    }

    fn maximize(&mut self) {
        if self.free == 0 || self.growth_count == 0 {
            if self.counts[self.count].flexible == 0 {
                self.index = self.count;
                self.phase = Phase::Expand;
                return;
            }
            self.index = 0;
            if let Some(basis) = self.basis {
                self.find_fr = Some(FindFr::new(
                    0..self.count,
                    i64::from(basis.raw()),
                    self.gap_sum(),
                ));
                self.phase = Phase::Flex;
            } else if self.min_content {
                self.fraction = Fraction::new(0, ONE_FR);
                self.phase = Phase::Expand;
            } else {
                self.phase = Phase::IntrinsicFlex;
            }
            return;
        }
        if self.index == self.count {
            self.free -= self.grown;
            self.grown = 0;
            self.prefix = 0;
            self.distributed = 0;
            self.index = 0;
            self.growth_count = core::mem::take(&mut self.next_growth_count);
            return;
        }
        let t = &mut self.tracks[self.index];
        self.index += 1;
        let room = t.limit() - t.base;
        if room > LayoutUnit::ZERO {
            self.prefix += 1;
            let end = share(self.free, self.prefix, self.growth_count as i128);
            let increase = unit(end - self.distributed).min(room);
            self.distributed = end;
            t.base = t.base + increase;
            self.base_sum = self.base_sum.add_unit(increase);
            self.grown += i64::from(increase.raw());
            self.next_growth_count += usize::from(t.limit() > t.base);
        }
    }

    fn flex(&mut self) {
        let search = self.find_fr.as_mut().unwrap();
        if let Some(fraction) = search.step(&mut self.tracks, true) {
            self.find_fr = None;
            self.fraction = fraction;
            self.phase = Phase::Expand;
        }
    }

    fn intrinsic_flex(&mut self) {
        if let Some(search) = &mut self.find_fr {
            if let Some(fraction) = search.step(&mut self.tracks, false) {
                self.fraction.include(fraction);
                self.find_fr = None;
            }
        } else if let Some((span, target)) = self.flex_items.pop() {
            let gaps = i64::from(self.gap.raw()) * span.len().saturating_sub(1) as i64;
            self.find_fr = Some(FindFr::new(span, i64::from(target.raw()), gaps));
        } else {
            self.phase = Phase::Expand;
        }
    }

    fn expand(&mut self) {
        if let Some(t) = self.tracks.get_mut(self.index) {
            let weight = t.weight();
            let fraction = self.fraction;
            if weight > 0 {
                let base = self.fr_remainder.expand(
                    fraction.numerator,
                    fraction.denominator,
                    weight,
                    t.base,
                );
                self.base_sum = self.base_sum.add_unit(base - t.base);
                t.base = base;
            }
            self.index += 1;
            return;
        }
        let used = unit(self.total());
        let preferred = self.basis.unwrap_or(used);
        // An automatic track absorbs the remaining space during alignment.
        // Its stretched extent already includes the preferred block size.
        let stretch = self.align == ContentAlign::Stretch && self.auto_count > 0;
        if self.intrinsic_bounds[1] && !stretch {
            self.max = self.max.min(used);
        }
        if self.intrinsic_bounds[0] {
            self.min = self.min.max(used);
        }
        self.inner = if self.ratio_minimum {
            preferred.max(used)
        } else {
            preferred
        }
        .min(self.max)
        .max(self.min);
        self.free = i64::from(self.inner.raw()) - self.total();
        self.index = 0;
        self.offset = 0;
        self.prefix = 0;
        self.distributed = 0;
        self.phase = Phase::Align;
    }

    fn position(&mut self) {
        let index = self.active_index as i64;
        let count = self.active_count as i64;
        let active = !self.tracks[self.index].collapsed;
        if active && self.active_index > 0 {
            self.offset += i64::from(self.gap.raw());
        }
        let positive = self.free.max(0);
        // Grid gutters have one used length. Quantize distributed alignment's
        // shared gap before adding it to each inter-track gutter.
        let spacing = match self.align {
            ContentAlign::End => self.free,
            ContentAlign::Center => self.free / 2,
            ContentAlign::Between if count > 1 => index * (positive / (count - 1)),
            ContentAlign::Around if count > 0 => {
                positive / (2 * count) + index * (positive / count)
            }
            ContentAlign::Evenly => (index + 1) * (positive / (count + 1)),
            _ => 0,
        };
        let track = &mut self.tracks[self.index];
        track.start = self.offset + spacing;
        if self.align == ContentAlign::Stretch && track.max == Breadth::Auto && positive > 0 {
            let remaining = (self.auto_count as i128 - self.prefix) as i64;
            let increase = (positive - self.distributed) / remaining;
            track.base = track.base + unit(increase);
            self.distributed += increase;
            self.prefix += 1;
        }
        self.offset += i64::from(track.base.raw());
        self.active_index += usize::from(active);
        self.index += 1;
    }
}

/// Synchronously maximizes, solves definite `fr` tracks, and positions a slice of
/// non-collapsed tracks using the exact arithmetic of `AxisSizing`.
pub(crate) fn finalize_simple_tracks(
    tracks: &mut [Track],
    gap: LayoutUnit,
    basis: Option<LayoutUnit>,
    min: LayoutUnit,
    max: LayoutUnit,
    align: ContentAlign,
) -> LayoutUnit {
    let count = tracks.len();
    let gap_sum = i64::from(gap.raw()) * count.saturating_sub(1) as i64;
    let mut base_sum = 0i64;
    let mut growth_count = 0usize;
    let mut auto_count = 0usize;
    let mut flex_count = 0usize;
    for t in tracks.iter_mut() {
        if basis.is_none() {
            t.base = t.limit();
        }
        base_sum += i64::from(t.base.raw());
        growth_count += usize::from(t.limit() > t.base);
        auto_count += usize::from(t.max == Breadth::Auto);
        flex_count += usize::from(t.weight() > 0);
    }

    // 1. Maximize tracks with room up to their growth limit.
    if let Some(b) = basis {
        let mut free = (i64::from(b.raw()) - (base_sum + gap_sum)).max(0);
        while free > 0 && growth_count > 0 {
            let mut grown = 0i64;
            let mut prefix = 0i128;
            let mut distributed = 0i64;
            let mut next_growth = 0usize;
            for t in tracks.iter_mut() {
                let room = t.limit() - t.base;
                if room > LayoutUnit::ZERO {
                    prefix += 1;
                    let end = share(free, prefix, growth_count as i128);
                    let inc = unit(end - distributed).min(room);
                    distributed = end;
                    t.base = t.base + inc;
                    base_sum += i64::from(inc.raw());
                    grown += i64::from(inc.raw());
                    next_growth += usize::from(t.limit() > t.base);
                }
            }
            free -= grown;
            growth_count = next_growth;
        }
    }

    // 2. Expand flexible (`fr`) tracks against a definite basis.
    if flex_count > 0 {
        if let Some(b) = basis {
            let mut find = FindFr::new(0..count, i64::from(b.raw()), gap_sum);
            let fraction = loop {
                if let Some(f) = find.step(tracks, true) {
                    break f;
                }
            };
            let mut rem = FrRemainder::default();
            for t in tracks.iter_mut() {
                let weight = t.weight();
                if weight > 0 {
                    let base = rem.expand(fraction.numerator, fraction.denominator, weight, t.base);
                    base_sum += i64::from((base - t.base).raw());
                    t.base = base;
                }
            }
        }
    }

    let total = base_sum + gap_sum;
    let used = unit(total);
    let inner = basis.unwrap_or(used).max(min).min(max);
    let free = i64::from(inner.raw()) - total;
    let positive = free.max(0);
    let mut offset = 0i64;
    let mut prefix = 0i128;
    let mut distributed = 0i64;
    let count_i = count as i64;
    for (idx, t) in tracks.iter_mut().enumerate() {
        if idx > 0 {
            offset += i64::from(gap.raw());
        }
        let i = idx as i64;
        let spacing = match align {
            ContentAlign::End => free,
            ContentAlign::Center => free / 2,
            ContentAlign::Between if count_i > 1 => i * (positive / (count_i - 1)),
            ContentAlign::Around if count_i > 0 => {
                positive / (2 * count_i) + i * (positive / count_i)
            }
            ContentAlign::Evenly => (i + 1) * (positive / (count_i + 1)),
            _ => 0,
        };
        t.start = offset + spacing;
        if align == ContentAlign::Stretch && t.max == Breadth::Auto && positive > 0 {
            let remaining = (auto_count as i128 - prefix) as i64;
            let inc = (positive - distributed) / remaining;
            t.base = t.base + unit(inc);
            distributed += inc;
            prefix += 1;
        }
        offset += i64::from(t.base.raw());
    }
    inner
}
