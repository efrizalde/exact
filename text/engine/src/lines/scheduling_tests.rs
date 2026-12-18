use super::*;

#[test]
fn synchronous_line_layout_shapes_without_waiting_for_a_reply() {
    #[derive(Default)]
    struct Waiting {
        shapes: usize,
        polls: usize,
        reply: bool,
        known: Option<ShapeParagraph>,
    }

    impl Shaper for Waiting {
        fn shape(&mut self, req: &exact_layout::ShapeRequest<'_>) -> exact_layout::ShapedRun {
            self.shapes += 1;
            let mut run = DeterministicShaper { em: 10. }.shape(req);
            run.unsafe_to_break = None;
            run.unsafe_to_concat = None;
            run
        }

        fn poll_text(&mut self, text: &ShapeParagraph) -> Poll<Option<ShapeParagraph>> {
            if let Some(known) = &self.known {
                assert_eq!(known, text);
                return Poll::Ready(Some(known.clone()));
            }
            self.known = Some(text.as_str().into());
            Poll::Pending
        }

        fn poll_shape(
            &mut self,
            req: &exact_layout::ShapeRequest<'_>,
        ) -> Poll<exact_layout::ShapedRun> {
            self.polls += 1;
            if std::mem::take(&mut self.reply) {
                Poll::Ready(self.shape(req))
            } else {
                assert!(self.polls % 2 == 1, "polled again before a reply");
                Poll::Pending
            }
        }

        fn metrics(&mut self, font: FontId) -> exact_layout::FontMetrics {
            DeterministicShaper { em: 10. }.metrics(font)
        }

        fn fallback(
            &mut self,
            text: &str,
            style: &exact_layout::FontStyle,
            lang: exact_layout::Lang,
        ) -> Vec<(Range<usize>, FontId)> {
            DeterministicShaper::default().fallback(text, style, lang)
        }

        fn word_boundaries(
            &mut self,
            _: &str,
            _: exact_layout::Lang,
        ) -> Option<exact_layout::Segmentation> {
            None
        }

        fn capabilities(&self) -> exact_layout::ShaperCapabilities {
            Default::default()
        }
    }

    let mut shaper = Waiting::default();
    let p = Prepared::new(
        &Items::plain("aa bb"),
        &[TextStyle::default()],
        Settings {
            width: LayoutUnit::from_raw(25 * 64),
            ..Default::default()
        },
        &mut shaper,
    )
    .unwrap();
    assert_eq!(p.runs.len(), 1);
    let before = shaper.shapes;
    let expected = p.layout(&mut shaper, None);
    assert_eq!(shaper.polls, 0);
    assert!(shaper.known.is_none());
    assert!(shaper.shapes > before);
    assert_eq!(
        expected
            .iter()
            .map(|line| line.bytes.clone())
            .collect::<Vec<_>>(),
        [0..3, 3..5]
    );

    let mut job = Preparation::new(
        Items::plain("aa bb"),
        std::rc::Rc::new(vec![TextStyle::default()]),
        p.settings.clone(),
        Waiting {
            reply: true,
            ..Default::default()
        },
        None,
        &CalcTable::default(),
        None,
        exact_layout::FragmentArena::default(),
    )
    .unwrap();
    assert!(job.step(&mut Budget::new(1)).is_pending());
    let (ready, host) = loop {
        if let Poll::Ready(result) = job.step(&mut Budget::new(1)) {
            break result.unwrap();
        }
    };
    assert!(ready.flow.text.ptr_eq(host.known.as_ref().unwrap()));
    assert_eq!(ready.breaks, p.breaks);

    struct MeasureGreedy(Vec<usize>);

    impl BalanceSearch for MeasureGreedy {
        fn poll(
            &mut self,
            budget: &mut Budget,
            measure: &mut dyn FnMut(usize, usize, &mut Budget) -> Poll<f64>,
        ) -> Poll<Vec<usize>> {
            match measure(0, self.0[0], budget) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(width) => {
                    assert_eq!(width, 20.);
                    Poll::Ready(std::mem::take(&mut self.0))
                }
            }
        }
    }

    assert_eq!(
        p.balanced(
            &mut shaper,
            BalancePolicy {
                select: |_, greedy, _, _| Box::new(MeasureGreedy(greedy.to_vec())),
                max_lines: 2,
            },
        ),
        expected,
    );
    assert_eq!(shaper.polls, 0);

    let mut job = p.job();
    let mut actual = Vec::new();
    let mut yielded = 0;
    loop {
        let before = (shaper.shapes, shaper.polls);
        match job.next(&p, &mut shaper, None, &mut Budget::new(u32::MAX)) {
            Poll::Pending => {
                assert_eq!((shaper.shapes, shaper.polls), (before.0, before.1 + 1));
                shaper.reply = true;
                yielded += 1;
            }
            Poll::Ready(Some(line)) => actual.push(line),
            Poll::Ready(None) => break,
        }
    }
    assert!(yielded > 0);
    assert_eq!(actual, expected);
}

#[test]
fn preparation_cancelled_before_poll_retires_item_chunks_in_steps() {
    for marks in [8_192, 65_536] {
        let text = "\u{200e}".repeat(marks);
        let arena = exact_layout::FragmentArena::default();
        let job = Preparation::new(
            Items::plain(&text),
            std::rc::Rc::new(vec![TextStyle::default()]),
            Settings::default(),
            DeterministicShaper::default(),
            None,
            &CalcTable::default(),
            None,
            arena.clone(),
        )
        .unwrap();
        let start = std::time::Instant::now();
        drop(job);
        let mut queue = arena.release_queue();
        let mut parts = 0;
        while queue.drain(1) == 1 {
            parts += 1;
        }
        // The last release call sees the end of the chunk iterator.
        assert_eq!(
            parts,
            marks / 256 + 1,
            "cancellation did not defer all item chunks"
        );
        println!(
            "{marks} marks, {parts} release steps, {} ns",
            start.elapsed().as_nanos()
        );
    }
}

#[test]
fn an_intrinsic_scan_yields_while_skipping_soft_breaks() {
    let text = "word ".repeat(512);
    let mut shaper = DeterministicShaper { em: 1. };
    let width = LayoutUnit::from_raw(4096 * 64);
    let mut p = Prepared::new(
        &Items::plain(&text),
        &[TextStyle::default()],
        Settings {
            width,
            ..Default::default()
        },
        &mut shaper,
    )
    .unwrap();
    p.set_filter(BreakFilter::MaxContent);
    assert!(p.breaks.len() >= 512);
    let band = |y, _| {
        if y == LayoutUnit::ZERO {
            vec![]
        } else {
            vec![(LayoutUnit::ZERO, width)]
        }
    };
    for bands in [None, Some(&band as &Exclusions<'_>)] {
        let expected = p.layout(&mut shaper, bands);
        assert_eq!(expected.len(), 1);
        let mut job = p.job();
        let mut spent = 0;
        loop {
            let mut budget = Budget::new(1);
            let step = job.next(&p, &mut shaper, bands, &mut budget);
            assert!(budget.spent > 0 || step.is_ready());
            spent += budget.spent as usize;
            if let Some(scan) = &job.scan {
                assert!(
                    scan.next <= spent,
                    "visited {} breaks with budget {spent}",
                    scan.next
                );
            }
            if let Poll::Ready(line) = step {
                assert!(
                    line.as_ref() == expected.first(),
                    "resuming changed the line"
                );
                assert!(spent >= p.breaks.len());
                break;
            }
            assert!(spent < text.len() * 8, "the scan restarted after yielding");
        }
    }
}

#[test]
fn one_break_reads_one_place_to_find_the_following_separator() {
    for count in [1024, 8192] {
        let mut items = Items::plain("XX ");
        for index in 0..count {
            items.push(
                ItemKind::AtomicInline {
                    node: NodeKey {
                        index,
                        generation: 0,
                    },
                    width: LayoutUnit::ZERO,
                    height: LayoutUnit::ZERO,
                    baseline: LayoutUnit::ZERO,
                    vertical_align: VerticalAlign::Baseline,
                    out_of_flow: true,
                },
                3..3,
                0,
            );
        }
        items.push_text("Y", 3, 0);
        let mut shaper = DeterministicShaper { em: 10. };
        let p = Prepared::new(
            &items,
            &[TextStyle::default()],
            Settings {
                width: LayoutUnit::from_raw(10 * 64),
                ..Default::default()
            },
            &mut shaper,
        )
        .unwrap();
        let mut job = p.job();
        let mut reads = 0;
        let line = loop {
            let mut budget = Budget::new(1);
            let result = job.next(&p, &mut shaper, None, &mut budget);
            let step = p.separator_reads.replace(0);
            assert!(step <= 1, "{count} positions cost {step} reads in one step");
            reads += step;
            if let Poll::Ready(line) = result {
                break line.unwrap();
            }
        };
        // The same bound must reject a scan to the next text cell.
        let scan = p.flow.cells[3..]
            .iter()
            .take_while(|c| c.is_place())
            .count();
        assert_eq!(scan, count as usize);
        assert_eq!(reads, 1);
        assert!(scan > 1);
        assert_eq!(line.bytes.end, 3);
        assert_eq!(line, p.layout(&mut shaper, None)[0]);
    }
}
