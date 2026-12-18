// A list replacement creates new measured leaves even for labels whose text and
// resolved metrics match a previous row. Keep short single-run answers in the
// window that owns the CoreText callback. LLP 1252 §7.
use exact_scene::text::{AxisOffer, Measurement, Paragraph, StyledPlatform};
use exact_scene::Metrics;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};

const BUCKETS: usize = 128;
const WAYS: usize = 8;
const MAX_BYTES: usize = 256;

pub(super) fn for_plan(
    platform: Box<dyn StyledPlatform>,
    plan: &exact_plan::Plan,
) -> Box<dyn StyledPlatform> {
    if const { super::LINKS.selection() & exact_core_plan::WINDOWS == 0 } {
        return platform;
    }
    if !crate::plan_has_list(plan) {
        return platform;
    }
    cached(platform)
}

fn cached(platform: Box<dyn StyledPlatform>) -> Box<dyn StyledPlatform> {
    Box::new(Labels {
        platform,
        hash: RandomState::new(),
        entries: RefCell::new((0..BUCKETS).map(|_| VecDeque::new()).collect()),
    })
}

struct Entry {
    text: Box<str>,
    paragraph: Paragraph,
    width: AxisOffer,
    answer: Metrics,
}

struct Labels {
    platform: Box<dyn StyledPlatform>,
    hash: RandomState,
    entries: RefCell<Vec<VecDeque<Entry>>>,
}

impl StyledPlatform for Labels {
    fn measure_single_line_field(&self, request: &Measurement<'_>) -> Metrics {
        self.platform.measure_single_line_field(request)
    }

    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let [run] = request.runs else {
            return self.platform.measure(request);
        };
        if run.text.len() > MAX_BYTES
            || run.style != request.paragraph.strut
            || run.inline.is_some()
            || !run.edges.is_empty()
            || request.height != AxisOffer::MaxContent
            || !request.exclusions.is_empty()
            || request.atoms != Default::default()
        {
            return self.platform.measure(request);
        }
        let text = run.text.as_ref();
        let width = request.width;
        let paragraph = request.paragraph;
        // A hash only selects a bounded search. All text bytes, the full resolved
        // paragraph (including font and wrapping) and the width must match.
        let offer = match width {
            AxisOffer::MinContent => u32::MAX,
            AxisOffer::MaxContent => u32::MAX - 1,
            AxisOffer::Definite(w) => w.to_bits(),
        };
        let index = self
            .hash
            .hash_one((text, offer, run.style.font_size.to_bits())) as usize
            % BUCKETS;
        if let Some(entry) = self.entries.borrow()[index].iter().find(|entry| {
            entry.width == width && entry.text.as_ref() == text && entry.paragraph == paragraph
        }) {
            return entry.answer;
        }
        let answer = self.platform.measure(request);
        if answer.width.is_finite() && answer.height.is_finite() && answer.baseline.is_finite() {
            let mut entries = self.entries.borrow_mut();
            let bucket = &mut entries[index];
            if bucket.len() == WAYS {
                bucket.pop_back();
            }
            bucket.push_front(Entry {
                text: text.into(),
                paragraph,
                width,
                answer,
            });
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_scene::text::{Paragraph, ResolvedStyle, TextRun};
    use std::cell::Cell;
    use std::rc::Rc;

    struct Counter(Rc<Cell<u32>>);
    impl StyledPlatform for Counter {
        fn measure_single_line_field(&self, request: &Measurement<'_>) -> Metrics {
            Metrics {
                height: 22.,
                ..self.measure(request)
            }
        }

        fn measure(&self, _: &Measurement<'_>) -> Metrics {
            self.0.set(self.0.get() + 1);
            Metrics {
                width: self.0.get() as f32,
                height: 12.,
                baseline: 9.,
            }
        }
    }

    #[test]
    fn dynamic_links_alone_do_not_enable_reuse_without_a_list() {
        let plan = contract::compile("component Hello\n  view\n    text \"Hello\"\n").unwrap();
        let count = Rc::new(Cell::new(0));
        let platform = for_plan(Box::new(Counter(count.clone())), &plan);
        let style = ResolvedStyle::initial();
        let label = Measurement {
            runs: &[TextRun::new("Hello", style)],
            paragraph: Paragraph::initial(style),
            width: AxisOffer::MaxContent,
            height: AxisOffer::MaxContent,
            atoms: Default::default(),
            exclusions: &[],
        };
        platform.measure(&label);
        platform.measure(&label);
        assert_eq!(count.get(), 2, "enabled list caching for a plain label");
    }

    #[test]
    fn seeded_replacement_labels_reuse_only_the_same_full_request_in_one_window() {
        let count = Rc::new(Cell::new(0));
        let open = || cached(Box::new(Counter(count.clone())));
        let first = open();
        let style = ResolvedStyle::initial();
        let runs = [TextRun::new("Invoice", style)];
        let mut r = Measurement {
            runs: &runs,
            paragraph: Paragraph::initial(style),
            width: AxisOffer::Definite(70.),
            height: AxisOffer::MaxContent,
            atoms: Default::default(),
            exclusions: &[],
        };
        let value = |r: &Measurement<'_>| first.measure(r).width;
        assert_eq!(value(&r), 1.);
        assert_eq!(value(&r), 1., "remeasured identical replacement");
        let separate = cached(Box::new(Counter(Rc::new(Cell::new(0)))));
        assert_eq!(separate.measure(&r).height, 12.);
        assert_eq!(separate.measure_single_line_field(&r).height, 22.);
        assert_eq!(separate.measure(&r).height, 12.);
        assert_eq!(open().measure(&r).width, 2., "shared windows");
        r.width = AxisOffer::Definite(69.);
        assert_eq!(value(&r), 3.);
        r.width = AxisOffer::MinContent;
        assert_eq!(value(&r), 4.);
        r.width = AxisOffer::MaxContent;
        assert_eq!(value(&r), 5.);
        r.paragraph.line_clamp = 1;
        assert_eq!(value(&r), 6.);
        let mut changed = style;
        changed.font_weight = 700;
        let bold = [TextRun::new("Invoice", changed)];
        r.runs = &bold;
        r.paragraph.strut = changed;
        assert_eq!(value(&r), 7.);
        let different = [TextRun::new("Receipt", changed)];
        r.runs = &different;
        assert_eq!(value(&r), 8.);
        assert_eq!(value(&r), 8.);
        r.height = AxisOffer::Definite(10.);
        assert_eq!(value(&r), 9.);
        assert_eq!(value(&r), 10., "unsupported offers must bypass reuse");
    }

    #[test]
    fn seeded_style_collisions_evict_and_oversized_labels_bypass() {
        let count = Rc::new(Cell::new(0));
        let labels = cached(Box::new(Counter(count.clone())));
        let measure = |text: &str, family: u16, size: f32| {
            let style = ResolvedStyle {
                font_family: family,
                font_size: size,
                ..ResolvedStyle::initial()
            };
            labels
                .measure(&Measurement {
                    runs: &[TextRun::new(text, style)],
                    paragraph: Paragraph::initial(style),
                    width: AxisOffer::MaxContent,
                    height: AxisOffer::MaxContent,
                    atoms: Default::default(),
                    exclusions: &[],
                })
                .width
        };
        // Font family is deliberately absent from the bucket hash.
        for family in 0..=WAYS as u16 {
            assert_eq!(measure("Total", family, 12.), f32::from(family) + 1.);
        }
        let after = WAYS as f32 + 1.;
        assert_eq!(measure("Total", 0, 12.), after + 1.);
        assert_eq!(measure("Total", 0, 12.), after + 1.);
        assert_eq!(measure("Total", 0, 24.), after + 2.);
        let large = "x".repeat(MAX_BYTES + 1);
        assert_eq!(measure(&large, 0, 12.), after + 3.);
        assert_eq!(measure(&large, 0, 12.), after + 4.);
    }
}
