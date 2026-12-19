use exact_layout::*;
fn raw(n: i32) -> LayoutUnit {
    LayoutUnit::from_raw(n)
}
fn input(s: &str) -> ShapeInput {
    ShapeInput {
        paragraph: s.into(),
        target: 0..s.len(),
        context: 0..s.len(),
        font: FontId(4),
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
        metric_revision: 1,
    }
}
struct TextFrame(u8);
impl SolverFrame for TextFrame {
    fn step(&mut self, c: &mut StepContext<'_>, _: &mut Budget) -> FrameStep {
        self.0 += 1;
        match self.0 {
            1 => FrameStep::Continue,
            2 => FrameStep::Shape(vec![(c.node, input(c.tree.text(c.node)))]),
            _ => {
                let (width, provisional) = match &c.shaping[0] {
                    Ok(run) => (run.glyphs.iter().map(|g| f64::from(g.advance)).sum(), None),
                    Err(_) => (0., Some(EstimateRevision(1))),
                };
                let height = c
                    .tree
                    .calc_table()
                    .resolve(CalcId(0), raw(0), Rounding::Trunc)
                    .unwrap();
                FrameStep::Finish(FrameAnswer::Layout(c.arena.insert(Fragment {
                    node: c.node,
                    key: c.key.unwrap(),
                    size: LayoutSize {
                        width: LayoutUnit::from_f64(width, Rounding::Ceil).unwrap(),
                        height,
                    },
                    provisional,
                    proof: HeightProof::Measured,
                    ..Default::default()
                })))
            }
        }
    }
}
fn session(id: u64, text: &str, px: f64) -> (LayoutSession, NodeKey) {
    let mut tree = SimpleTree::default();
    tree.begin_turn();
    tree.calc.insert(CalcExpression {
        px,
        fraction: 0.,
        ..Default::default()
    });
    let k = tree.insert(None, BoxStyle::default());
    tree.set_text(k, text.into());
    (
        LayoutReleases::default().into_job(
            id,
            1,
            tree,
            SolverRegistry::new(|_, _| Ok(Box::new(TextFrame(0)))),
        ),
        k,
    )
}
fn start(j: &mut LayoutJob, node: NodeKey) {
    j.start(node, ConstraintSpace::default(), Solver::Block)
        .unwrap()
}
fn slice(j: &mut LayoutJob) -> Poll {
    j.step(&mut Budget::new(1))
}
fn run(j: &mut LayoutJob) -> AcceptedLayout {
    for _ in 0..30 {
        match slice(j) {
            Poll::Done(a) => return a,
            Poll::Refused(error) => panic!("unexpected layout refusal: {error:?}"),
            Poll::Yielded => (),
            Poll::NeedsShaping(batch) => {
                for (t, input) in batch.requests {
                    j.deliver_shaping(
                        t,
                        Ok(DeterministicShaper::default().shape(&input.request())),
                    )
                    .unwrap()
                }
            }
        }
    }
    panic!("layout did not finish")
}
fn wait_shape(j: &mut LayoutJob) -> (ShapeTicket, ShapeInput) {
    for _ in 0..8 {
        match slice(j) {
            Poll::NeedsShaping(mut b) => return b.requests.pop().unwrap(),
            Poll::Refused(error) => panic!("unexpected layout refusal: {error:?}"),
            Poll::Yielded => (),
            Poll::Done(_) => panic!("expected a cache miss"),
        }
    }
    panic!("job failed to request shaping")
}
#[test]
fn cancelled_shaping_cannot_resume_and_its_metric_result_is_reused() {
    let (mut j, k) = session(32, "first", 4.);
    start(&mut j, k);
    let first = run(&mut j).root;
    assert_eq!(
        j.write(move |t| t.set_text(k, "second".into())),
        WriteDisposition::Applied
    );
    start(&mut j, k);
    let (stale, request) = wait_shape(&mut j);
    assert_eq!(j.write(move |t| t.touch(k)), WriteDisposition::Applied);
    start(&mut j, k);
    assert_eq!(j.accepted_root(), Some(first));
    let result = DeterministicShaper::default().shape(&request.request());
    assert_eq!(j.deliver_shaping(stale, Ok(result.clone())), Err(Stale));
    assert_eq!(j.deliver_shaping(stale, Ok(result)), Err(Stale));
    let accepted = loop {
        match slice(&mut j) {
            Poll::Done(a) => break a,
            Poll::Refused(error) => panic!("unexpected layout refusal: {error:?}"),
            Poll::Yielded => (),
            Poll::NeedsShaping(_) => panic!("reissued cached shape"),
        }
    };
    let (mut fresh, k2) = session(80, "first", 4.);
    assert_eq!(
        fresh.write(move |t| t.set_text(k2, "second".into())),
        WriteDisposition::Applied
    );
    assert_eq!(fresh.write(move |t| t.touch(k2)), WriteDisposition::Applied);
    start(&mut fresh, k2);
    let fresh_root = run(&mut fresh).root;
    assert_eq!(
        canonicalize_fragment_tree(j.arena(), accepted.root),
        canonicalize_fragment_tree(fresh.arena(), fresh_root)
    );
    assert_eq!(accepted.receipt.base_root, Some(first));
    start(&mut j, k);
    let mut b = Budget::new(1);
    assert!(matches!(j.step(&mut b),Poll::Done(AcceptedLayout{root,..}) if root==accepted.root));
    assert_eq!(b.spent, 1);
}
#[test]
fn two_cancellations_hold_writes_only_during_solver_work() {
    let (mut j, k) = session(10, "zero", 3.);
    for value in ["one", "two"] {
        start(&mut j, k);
        assert!(matches!(slice(&mut j), Poll::Yielded));
        assert_eq!(
            j.write(move |t| t.set_text(k, value.into())),
            WriteDisposition::Applied
        );
    }
    assert_eq!(j.consecutive_cancellations(), 2);
    start(&mut j, k);
    assert_eq!(
        j.write(move |t| t.set_text(k, "three".into())),
        WriteDisposition::Queued
    );
    assert_eq!(j.tree().text(k), "two");
    let (t, req) = wait_shape(&mut j);
    assert_eq!(j.tree().text(k), "three");
    assert_eq!(
        j.deliver_shaping(t, Ok(DeterministicShaper::default().shape(&req.request()))),
        Err(Stale)
    );
    start(&mut j, k);
    let (t, req) = wait_shape(&mut j);
    assert_eq!(
        j.write(move |t| t.set_text(k, "two".into())),
        WriteDisposition::Applied
    );
    assert_eq!(
        j.deliver_shaping(t, Ok(DeterministicShaper::default().shape(&req.request()))),
        Err(Stale)
    );
    start(&mut j, k);
    assert_eq!(
        j.write(move |t| t.set_text(k, "four".into())),
        WriteDisposition::Queued
    );
    let accepted = run(&mut j);
    assert_eq!(j.tree().text(k), "four");
    assert_eq!(j.consecutive_cancellations(), 0);
    assert_eq!(j.arena().get(accepted.root).size.width, raw(3 * 16 * 64));
    start(&mut j, k);
    let current = run(&mut j);
    assert_eq!(j.arena().get(current.root).size.width, raw(4 * 16 * 64));
}
#[test]
fn interleaved_sessions_equal_their_solo_runs_and_reject_each_others_tickets() {
    let (mut a, ka) = session(4, "a", 17.);
    let (mut b, kb) = session(5, "bb", 39.);
    start(&mut a, ka);
    start(&mut b, kb);
    assert!(matches!(slice(&mut a), Poll::Yielded));
    assert!(matches!(slice(&mut b), Poll::Yielded));
    let (ta, ia) = wait_shape(&mut a);
    let (tb, ib) = wait_shape(&mut b);
    let mut shaper = DeterministicShaper::default();
    assert_eq!(
        b.deliver_shaping(ta, Ok(shaper.shape(&ia.request()))),
        Err(Stale)
    );
    b.deliver_shaping(tb, Ok(shaper.shape(&ib.request())))
        .unwrap();
    a.deliver_shaping(ta, Ok(shaper.shape(&ia.request())))
        .unwrap();
    let rb = run(&mut b).root;
    let ra = run(&mut a).root;
    for (j, r, text, h) in [(&a, ra, "a", 17.), (&b, rb, "bb", 39.)] {
        let (mut solo, k) = session(8, text, h);
        start(&mut solo, k);
        let expected = run(&mut solo).root;
        assert_eq!(
            canonicalize_fragment_tree(j.arena(), r),
            canonicalize_fragment_tree(solo.arena(), expected)
        );
    }
}
#[test]
fn failure_delivers_provisional_geometry_and_retries_the_next_layout() {
    let (mut j, k) = session(1, "abc", 0.);
    start(&mut j, k);
    let (t, _) = wait_shape(&mut j);
    j.deliver_shaping(t, Err(ShapeFailure::Unavailable))
        .unwrap();
    let r = run(&mut j).root;
    assert!(j.arena().get(r).provisional.is_some());
    start(&mut j, k);
    let settled = run(&mut j).root;
    assert!(j.arena().get(settled).provisional.is_none());
    assert_ne!(r, settled);
}
#[test]
fn optional_factories_refuse_by_name_and_budget_never_overcharges() {
    let registry = SolverRegistry::new(|_, _| Ok(Box::new(TextFrame(0))));
    for (solver, name) in [
        (Solver::Flex, "flex"),
        (Solver::Grid, "grid"),
        (Solver::Table, "table"),
        (Solver::Sticky, "sticky"),
        (Solver::Columns, "columns"),
        (Solver::Shapes, "shapes"),
        (Solver::Balance, "balance"),
    ] {
        assert!(
            matches!(registry.factory(solver)(NodeKey::default(),&QuestionKind::Layout(ConstraintSpace::default())),Err(LayoutRefusal::UnlinkedSolver(s)) if s==name)
        )
    }
    let mut b = Budget::new(3);
    assert!(!b.charge(4));
    assert_eq!(b, Budget::new(3));
    assert!(b.charge(3));
    assert!(!b.charge(1));
}
#[test]
fn deterministic_shaper_uses_paragraph_byte_clusters_in_visual_order() {
    let mut s = DeterministicShaper { em: 10. };
    let mut i = input("xé水z");
    i.target = 1..6;
    i.level = BidiLevel(1);
    let run = s.shape(&i.request());
    assert_eq!(
        run.glyphs
            .iter()
            .map(|g| (g.id, g.cluster, g.advance))
            .collect::<Vec<_>>(),
        [('水' as u32, 3, 10.), ('é' as u32, 1, 10.)]
    );
    assert!(i.request().accepts(&run));
    let mut shared_cluster = run;
    shared_cluster.glyphs[1].cluster = shared_cluster.glyphs[0].cluster;
    assert!(i.request().accepts(&shared_cluster));
    assert_eq!(s.metrics(i.font).ascent, 8.);
    assert_eq!(s.metrics(i.font).descent, 2.);
    assert_eq!(
        s.fallback("á", &FontStyle::default(), Lang(0)),
        [(0..3, FontId(0))]
    );
    assert!(s.capabilities().range_in_context);
}

#[test]
fn inverted_shaping_range_is_provisional_and_never_cached() {
    struct Inverted(TextFrame);
    impl SolverFrame for Inverted {
        fn step(&mut self, c: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
            if !c.shaping.is_empty() {
                assert_eq!(c.shaping, [Err(ShapeFailure::InvalidReply)]);
            }
            match self.0.step(c, budget) {
                FrameStep::Shape(mut batch) => {
                    batch[0].1.target.start = 1;
                    batch[0].1.target.end = 0;
                    FrameStep::Shape(batch)
                }
                step => step,
            }
        }
    }
    let mut tree = SimpleTree::default();
    tree.calc.insert(CalcExpression {
        px: 0.,
        fraction: 0.,
        ..Default::default()
    });
    let k = tree.insert(None, BoxStyle::default());
    tree.set_text(k, "a".into());
    let registry = SolverRegistry::new(|_, _| Ok(Box::new(Inverted(TextFrame(0)))));
    let releases = LayoutReleases::default();
    let mut invalid = releases.job(12, 1, tree, registry);
    start(&mut invalid, k);
    for _ in 0..2 {
        let result = loop {
            match slice(&mut invalid) {
                Poll::NeedsShaping(batch) => {
                    panic!("invalid range reached the host: {:?}", batch.requests)
                }
                Poll::Refused(error) => panic!("unexpected layout refusal: {error:?}"),
                Poll::Yielded => (),
                Poll::Done(result) => break result,
            }
        };
        assert!(invalid.arena().get(result.root).provisional.is_some());
        invalid.cancel();
        assert_eq!(invalid.accepted_root(), Some(result.root));
        start(&mut invalid, k);
    }
}

#[test]
fn unordered_clusters_are_provisional_and_never_cached() {
    let (mut job, root) = session(41, "abc", 0.);
    start(&mut job, root);
    let (ticket, request) = wait_shape(&mut job);
    let mut reply = DeterministicShaper::default().shape(&request.request());
    reply.glyphs.rotate_right(1);
    assert_eq!(
        reply
            .glyphs
            .iter()
            .map(|glyph| glyph.cluster)
            .collect::<Vec<_>>(),
        [2, 0, 1]
    );
    job.deliver_shaping(ticket, Ok(reply)).unwrap();
    let provisional = run(&mut job);
    assert!(job.arena().get(provisional.root).provisional.is_some());
    start(&mut job, root);
    let (ticket, request) = wait_shape(&mut job);
    job.cancel();
    assert_eq!(job.accepted_root(), Some(provisional.root));
    let reply = DeterministicShaper::default().shape(&request.request());
    assert_eq!(job.deliver_shaping(ticket, Ok(reply)), Err(Stale));
    start(&mut job, root);
    let accepted = run(&mut job);
    assert!(job.arena().get(accepted.root).provisional.is_none());
}

#[test]
fn editing_a_paragraph_evicts_old_shapes() {
    let (mut job, node) = session(1, "initial", 1.);
    start(&mut job, node);
    run(&mut job);
    for i in 0..256 {
        assert_eq!(
            job.write(move |tree| tree.set_text(node, i.to_string())),
            WriteDisposition::Applied
        );
        start(&mut job, node);
        run(&mut job);
    }
    assert_eq!(
        job.write(move |tree| tree.set_text(node, "initial".into())),
        WriteDisposition::Applied
    );
    start(&mut job, node);
    let (_, request) = wait_shape(&mut job);
    assert_eq!(&*request.paragraph, "initial");
}

#[test]
fn dispatch_refusal_preserves_the_root_until_a_vertical_box_leaves_layout() {
    let (mut job, root) = session(7, "root", 0.);
    start(&mut job, root);
    let accepted = run(&mut job).root;
    assert_eq!(
        job.write(move |tree| {
            let parent = tree.insert(Some(root), BoxStyle::default());
            let mut vertical = BoxStyle::default();
            vertical.writing.mode = WritingMode::SidewaysRl;
            tree.insert(Some(parent), vertical);
        }),
        WriteDisposition::Applied
    );
    for solver in [Solver::Block, Solver::Flex, Solver::Grid, Solver::Columns] {
        assert_eq!(
            job.start(root, ConstraintSpace::default(), solver),
            Err(LayoutRefusal::UnsupportedWritingMode)
        );
        assert_eq!(job.accepted_root(), Some(accepted));
    }
    let parent = job.tree().children(root)[0];
    assert_eq!(
        job.write(move |tree| {
            tree.set_style(
                parent,
                BoxStyle {
                    display: Display::None,
                    ..Default::default()
                },
            )
        }),
        WriteDisposition::Applied
    );
    start(&mut job, root);
    run(&mut job);
    assert_eq!(
        job.write(move |tree| tree.set_style(parent, BoxStyle::default())),
        WriteDisposition::Applied
    );
    assert_eq!(
        job.start(root, ConstraintSpace::default(), Solver::Block),
        Err(LayoutRefusal::UnsupportedWritingMode)
    );
    assert_eq!(
        job.write(move |tree| tree.remove(parent)),
        WriteDisposition::Applied
    );
    start(&mut job, root);
    run(&mut job);
}

#[test]
fn vertical_contents_counts_only_text_that_produces_a_box() {
    let (mut job, root) = session(1, "root", 0.);
    assert_eq!(
        job.write(move |tree| {
            let mut style = BoxStyle {
                display: Display::Contents,
                ..Default::default()
            };
            style.writing.mode = WritingMode::SidewaysRl;
            let wrapper = tree.insert(Some(root), style);
            tree.set_text(wrapper, " ".into());
        }),
        WriteDisposition::Applied
    );
    start(&mut job, root);
    let accepted = run(&mut job).root;
    let wrapper = job.tree().children(root)[0];
    assert_eq!(
        job.write(move |tree| {
            tree.set_text_style(
                wrapper,
                TextStyle {
                    white_space: WhiteSpace::Pre,
                    ..Default::default()
                },
            )
        }),
        WriteDisposition::Applied
    );
    assert_eq!(
        job.start(root, ConstraintSpace::default(), Solver::Block),
        Err(LayoutRefusal::UnsupportedWritingMode)
    );
    assert_eq!(job.accepted_root(), Some(accepted));
    assert_eq!(
        job.write(move |tree| tree.set_text(wrapper, String::new())),
        WriteDisposition::Applied
    );
    start(&mut job, root);
    run(&mut job);
}

#[test]
fn moving_an_intrinsic_keyword_between_formatting_contexts_updates_admission() {
    let flex = BoxStyle {
        display: Display::Flex,
        ..Default::default()
    };
    let wrapper = BoxStyle {
        display: Display::Contents,
        ..Default::default()
    };
    let mut style = BoxStyle::default();
    style
        .flex_item_keywords
        .set_basis(Some(IntrinsicSizeKeyword::FitContent));
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, flex.clone());
    let group = tree.insert(Some(root), wrapper.clone());
    let item = tree.insert(Some(group), style);
    let block = tree.insert(Some(root), BoxStyle::default());
    let releases = LayoutReleases::default();
    let mut job = releases.job(
        1,
        1,
        tree,
        SolverRegistry::new(|_, _| Err(LayoutRefusal::UnlinkedSolver("test"))),
    );
    let check = |job: &mut LayoutJob, expected| {
        assert_eq!(
            job.start(root, ConstraintSpace::default(), Solver::Block),
            Err(expected)
        );
    };
    let accepted_context = LayoutRefusal::UnlinkedSolver("test");
    let refused_context = LayoutRefusal::MisplacedFlexItemKeywords;
    check(&mut job, accepted_context);
    assert_eq!(
        job.write(move |tree| tree.reparent(group, block, 0)),
        WriteDisposition::Applied
    );
    check(&mut job, refused_context);
    assert_eq!(
        job.write(move |tree| tree.set_style(block, flex)),
        WriteDisposition::Applied
    );
    check(&mut job, accepted_context);
    assert_eq!(
        job.write(move |tree| tree.set_style(group, BoxStyle::default())),
        WriteDisposition::Applied
    );
    check(&mut job, refused_context);
    assert_eq!(
        job.write(move |tree| tree.remove(item)),
        WriteDisposition::Applied
    );
    check(&mut job, accepted_context);
}

/// Edits made in place keep the same count as the whole-tree edits, and an undone
/// edit gives back the verdict that held before it.
#[test]
fn an_intrinsic_keyword_edited_in_place_updates_admission_and_undoing_restores_it() {
    let flex = BoxStyle {
        display: Display::Flex,
        ..Default::default()
    };
    let wrapper = BoxStyle {
        display: Display::Contents,
        ..Default::default()
    };
    let mut keyword = BoxStyle::default();
    keyword
        .flex_item_keywords
        .set_basis(Some(IntrinsicSizeKeyword::FitContent));
    let releases = LayoutReleases::default();
    let mut job = releases.job(
        1,
        1,
        SimpleTree::default(),
        SolverRegistry::new(|_, _| Err(LayoutRefusal::UnlinkedSolver("test"))),
    );
    job.begin_txn();
    let root = job.txn_insert(None, flex.clone());
    let group = job.txn_insert(Some(root), wrapper);
    let item = job.txn_insert(Some(group), keyword.clone());
    let block = job.txn_insert(Some(root), BoxStyle::default());
    let stray = job.txn_insert(None, keyword.clone());
    while !job.commit_txn(&mut Budget::new(1)) {}
    let read = LayoutRefusal::UnlinkedSolver("test");
    let unread = LayoutRefusal::MisplacedFlexItemKeywords;
    let check = |job: &mut LayoutJob, expected: &LayoutRefusal| {
        assert_eq!(
            job.start(root, ConstraintSpace::default(), Solver::Block),
            Err(*expected)
        );
    };
    check(&mut job, &read);
    type Edit = Box<dyn Fn(&mut LayoutJob)>;
    let edits: [(Edit, &LayoutRefusal); 6] = [
        (
            Box::new(move |job| job.txn_reparent(group, block, 0)),
            &unread,
        ),
        (
            Box::new({
                let flex = flex.clone();
                move |job| job.txn_set_style(block, flex.clone())
            }),
            &read,
        ),
        (
            Box::new(move |job| job.txn_set_style(group, BoxStyle::default())),
            &unread,
        ),
        (
            Box::new(move |job| {
                job.txn_remove_begin(item);
                while !job.txn_remove_step() {}
            }),
            &read,
        ),
        (
            Box::new(move |job| job.txn_reparent(stray, group, 0)),
            &unread,
        ),
        (
            Box::new({
                let keyword = keyword.clone();
                move |job| {
                    job.txn_set_style(group, flex.clone());
                    job.txn_insert(Some(group), keyword.clone());
                }
            }),
            &read,
        ),
    ];
    let mut before = &read;
    for (edit, after) in &edits {
        job.begin_txn();
        edit(&mut job);
        job.rollback_txn(&mut Budget::new(u32::MAX)).unwrap();
        check(&mut job, before);
        job.begin_txn();
        edit(&mut job);
        assert!(job.commit_txn(&mut Budget::new(u32::MAX)));
        check(&mut job, after);
        before = after;
    }
    // The same edits made on the tree itself.
    assert_eq!(
        job.write(move |tree| tree.set_style_local(group, BoxStyle::default(), &mut Vec::new())),
        WriteDisposition::Applied
    );
    check(&mut job, &unread);
    assert_eq!(
        job.write(move |tree| {
            for key in [tree.children(group)[1], stray] {
                tree.remove_one_local(key, &mut Vec::new());
            }
        }),
        WriteDisposition::Applied
    );
    check(&mut job, &read);
    assert_eq!(
        job.write(move |tree| {
            tree.insert_local(Some(group), keyword, &mut Vec::new());
        }),
        WriteDisposition::Applied
    );
    check(&mut job, &unread);
}

#[test]
fn a_large_reply_is_checked_across_slices_before_it_can_be_reused() {
    let (mut job, root) = session(53, &"a".repeat(3000), 0.);
    start(&mut job, root);
    let (ticket, input) = wait_shape(&mut job);
    let mut reply = DeterministicShaper::default().shape(&input.request());
    reply.glyphs[1024].cluster = 0;
    job.deliver_shaping(ticket, Ok(reply)).unwrap();
    assert!(matches!(slice(&mut job), Poll::Yielded));
    let provisional = run(&mut job);
    assert!(job.arena().get(provisional.root).provisional.is_some());

    start(&mut job, root);
    let (ticket, input) = wait_shape(&mut job);
    let reply = DeterministicShaper::default().shape(&input.request());
    job.deliver_shaping(ticket, Ok(reply)).unwrap();
    assert!(matches!(slice(&mut job), Poll::Yielded));
    job.cancel();
    start(&mut job, root);
    loop {
        match slice(&mut job) {
            Poll::Yielded => (),
            Poll::Done(accepted) => {
                assert!(job.arena().get(accepted.root).provisional.is_none());
                break;
            }
            other => {
                panic!("expected the checked metric result of the cancelled layout: {other:?}")
            }
        }
    }
}

#[test]
fn configured_questions_bypass_only_their_own_solver_pool() {
    struct Counter(i32);
    impl SolverFrame for Counter {
        fn prepare_for_pool(&mut self) -> bool {
            assert_ne!(self.0, 42, "configured solver entered the pool");
            true
        }

        fn recycle(&mut self, _: NodeKey, _: &QuestionKind) -> bool {
            self.0 += 1;
            true
        }

        fn step(&mut self, ctx: &mut StepContext<'_>, _: &mut Budget) -> FrameStep {
            let mut fragment = Fragment {
                node: ctx.node,
                key: ctx.key.unwrap(),
                ..Default::default()
            };
            fragment.size.width = raw(self.0);
            FrameStep::Finish(FrameAnswer::Layout(ctx.arena.insert(fragment)))
        }
    }
    let mut tree = SimpleTree::default();
    let [first, special, last] = [(); 3].map(|_| tree.insert(None, BoxStyle::default()));
    let registry =
        SolverRegistry::new(|_, _| Ok(Box::new(Counter(1)))).with_configured_factory(move |q| {
            if q.node == special {
                Some(Ok(Box::new(Counter(42))))
            } else {
                None
            }
        });
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    for (key, value) in [(first, 1), (special, 42), (last, 2)] {
        start(&mut job, key);
        let root = run(&mut job).root;
        assert_eq!(job.arena().get(root).size.width, raw(value));
    }
}
