//! The seam's own tests, and the driver double other modules' tests mount.
use super::*;
use crate::{CoreFault, CoreSession, CoreVerdict, RefusalCause};

/// Every box is 100 points wide at its declared height; a scroll box's port is inset
/// by its layout border.
#[derive(Default)]
pub(crate) struct MockDriver {
    staged: Vec<(SlotId, i32, Option<i32>)>,
    committed: Vec<(SlotId, i32, Option<i32>)>,
}
impl LayoutDriver for MockDriver {
    fn set_root_font(&mut self, _: crate::style_ir::BodyFont) -> Result<bool, crate::CoreFault> {
        Ok(false)
    }
    fn set_text_source(&mut self, _: &TextSource) {}

    fn retire(self: Box<Self>) -> LayoutRetirement {
        Box::new(|| true)
    }
    fn begin(&mut self) {
        self.staged = self.committed.clone();
    }
    fn commit(&mut self) -> bool {
        self.committed = self.staged.clone();
        true
    }
    fn rollback(&mut self) -> Option<u64> {
        self.staged = self.committed.clone();
        Some(0)
    }
    fn mount(
        &mut self,
        id: SlotId,
        _: Option<SlotId>,
        kind: LayoutKind,
        style: &ComputedStyle,
        _: &str,
        _: Option<Constraints>,
    ) -> Result<bool, CoreFault> {
        let h = style.height.length(0)?.unwrap_or(1024);
        let border = style.border.length(0)?.unwrap_or(0);
        self.staged
            .push((id, h, (kind == LayoutKind::Scroll).then_some(border)));
        Ok(true)
    }
    fn unmount(&mut self, id: SlotId) -> Result<bool, CoreFault> {
        self.staged.retain(|(k, ..)| *k != id);
        Ok(true)
    }
    fn place_before(&mut self, _: SlotId, _: SlotId, _: Option<SlotId>) -> Result<(), CoreFault> {
        Ok(())
    }
    fn set_style(&mut self, id: SlotId, style: &ComputedStyle) -> Result<(), CoreFault> {
        let h = style.height.length(0)?.unwrap_or(1024);
        let border = style.border.length(0)?.unwrap_or(0);
        if let Some(entry) = self.staged.iter_mut().find(|(k, ..)| *k == id) {
            entry.1 = h;
            entry.2 = entry.2.map(|_| border);
        }
        Ok(())
    }
    fn set_text(&mut self, _: SlotId, _: &str) -> Result<bool, CoreFault> {
        Ok(true)
    }
    fn set_kind(&mut self, _: SlotId, _: LayoutKind) -> Result<(), CoreFault> {
        Ok(())
    }
    fn constrain_root(&mut self, _: SlotId, _: Constraints) -> Result<(), CoreFault> {
        Ok(())
    }
    fn flush<'a>(
        &'a mut self,
        _: &'a TextSource,
        emit: &'a mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> LayoutFlush<'a> {
        Box::pin(async move {
            for &(id, h, border) in &self.staged {
                emit(LayoutDelta {
                    id,
                    rect: Rect {
                        x: 0,
                        y: 0,
                        width: 6400,
                        height: h,
                    },
                    baseline: h,
                    first_line: 0,
                    participates: true,
                    interior: border.map(|b| {
                        LayoutInterior::Scroll(ScrollBounds {
                            left: b,
                            top: b,
                            width: 6400 - 2 * b,
                            height: h - 2 * b,
                            overflow_width: 6400 - 2 * b,
                            overflow_height: h - b,
                            overflow_bottom: h - b,
                            padding: [0; 4],
                        })
                    }),
                })?;
            }
            Ok(DriverStats::default())
        })
    }
}

#[test]
fn unlinked_driver_refuses_layout_turn() {
    let mut s = CoreSession::new(1);
    let verdict = s.turn(|t| {
        t.layout_node(
            "hi",
            None,
            LayoutKind::Text,
            Constraints::new(6400, 6400),
            StyleSite::default(),
        )
    });
    assert_eq!(
        verdict,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::InvalidPlan
        )))
    );
}

#[test]
fn refusal_observer_rejects_skipped_layout_replay() {
    for skip in [false, true] {
        let mut s = CoreSession::new(4);
        s.set_layout_driver(Some(Box::new(MockDriver::default())));
        let id = s
            .turn(|t| {
                t.layout_node(
                    "a",
                    None,
                    LayoutKind::Text,
                    Constraints::new(6400, 6400),
                    StyleSite::default(),
                )
            })
            .unwrap();
        let before = s.layout.row(id).unwrap().clone();
        let new = StyleSite::new(
            StyleIr::compile(&[StyleRule {
                selector: Selector::default(),
                specificity: 1,
                order: 0,
                property: StylePropId::HEIGHT,
                operand: StyleOperand::Value(StyleValue::Length(4096)),
            }])
            .unwrap(),
        );
        s.limits().committed_effects = 0;
        let verdict = s.turn(|t| {
            t.propose_effect(99)?;
            t.set_layout_style(id, new)?;
            t.into_view(|q| {
                assert_eq!(q.layout(id)?.rect.height, 4096);
                if skip {
                    q.turn.session.scratch.journal.drop_layout_records();
                }
                Ok(())
            })
        });
        assert_eq!(
            verdict,
            Err(CoreVerdict::Refused(RefusalCause::Fault(
                CoreFault::AllocationRefused
            )))
        );
        assert_eq!(*s.layout.row(id).unwrap() == before, !skip);
        let next = s.turn(|t| t.into_view(|q| q.layout(id))).unwrap();
        assert_eq!(next == before.output(), !skip);
    }
}

/// A refused turn leaves the styles last shared as the turn before left them: its own
/// are gone and none it replaced is lost, so the next box styled like a kept one holds
/// that one's allocation. Seed: a rollback that skips the kept styles' records keeps the
/// refused turn's styles and has lost the committed ones.
#[test]
fn a_refused_turn_restores_the_kept_styles() {
    let site = |height: i32| {
        StyleSite::new(
            StyleIr::compile(&[StyleRule {
                selector: Selector::default(),
                specificity: 1,
                order: 0,
                property: StylePropId::HEIGHT,
                operand: StyleOperand::Value(StyleValue::Length(height)),
            }])
            .unwrap(),
        )
    };
    let space = Constraints::new(6400, 6400);
    for skip in [false, true] {
        let mut s = CoreSession::new(4);
        s.set_layout_driver(Some(Box::new(MockDriver::default())));
        // As many boxes as styles are kept, each styled apart: the list is full.
        let ids: Vec<_> = s
            .turn(|t| {
                let mount = |h| t.layout_node("a", None, LayoutKind::Text, space, site(h));
                (1024..).take(KEPT).map(mount).collect()
            })
            .unwrap();
        let (kept, oldest) = (s.layout.styles.clone(), s.layout.oldest);
        assert_eq!(kept.len(), KEPT);
        s.limits().committed_effects = 0;
        let verdict = s.turn(|t| {
            t.propose_effect(99)?;
            // Each new style takes the place of one the turn before left.
            for (&id, height) in ids.iter().zip(8192..) {
                let value = StyleOperand::Value(StyleValue::Length(height));
                t.set_style_value(id, StylePropId::HEIGHT, Some(value))?;
            }
            t.into_view(|q| {
                let seam = &mut q.turn.session.layout;
                assert!(seam
                    .styles
                    .iter()
                    .zip(&kept)
                    .all(|(a, b)| !a.style.0.identical(&b.style.0)));
                if skip {
                    q.turn.session.scratch.journal.drop_style_records();
                }
                Ok(())
            })
        });
        assert_eq!(
            verdict,
            Err(CoreVerdict::Refused(RefusalCause::Fault(
                CoreFault::AllocationRefused
            )))
        );
        let restored = s.layout.oldest == oldest
            && s.layout.styles.len() == kept.len()
            && (s.layout.styles.iter().zip(&kept)).all(|(a, b)| a.style.0.identical(&b.style.0));
        assert_eq!(restored, !skip);
        let like_first = s
            .turn(|t| t.layout_node("b", None, LayoutKind::Text, space, site(1024)))
            .unwrap();
        let (new, first) = (s.layout.row(like_first), s.layout.row(ids[0]));
        let shared = new.unwrap().style.0.identical(&first.unwrap().style.0);
        assert_eq!(shared, !skip);
    }
}

/// What a body change costs where one box is named: the restyle visits and the
/// words of the set read to find the named boxes. `sparse` first marks the box in
/// the last slot the session can address and frees it; `root` names the root's own
/// size, and no other box is mounted.
#[cfg(debug_assertions)]
fn body_change(sparse: bool, root: bool) -> (u64, u64) {
    let named = || {
        StyleSite::new(
            StyleIr::compile(&[StyleRule {
                selector: Selector::default(),
                specificity: 1,
                order: 0,
                property: StylePropId::FONT_SIZE,
                operand: StyleOperand::Value(StyleValue::NamedFont(0)),
            }])
            .unwrap(),
        )
    };
    let mut s = CoreSession::new(4);
    s.layout
        .link(named::FontColumn::default(), Some(named::NAMED_STYLES));
    s.set_layout_driver(Some(Box::new(MockDriver::default())));
    let space = Constraints::new(6400, 6400);
    let top = s
        .turn(|t| {
            let (kind, text) = (LayoutKind::Container, LayoutKind::Text);
            let plain = StyleSite::default;
            if root {
                return t.layout_node("", None, kind, space, named());
            }
            let top = t.layout_node("", None, kind, space, plain())?;
            for _ in 0..8 {
                t.layout_node("a", Some(top), text, space, plain())?;
            }
            t.layout_node("a", Some(top), text, space, named())?;
            Ok(top)
        })
        .unwrap();
    if sparse {
        let mut j = TxnJournal::default();
        let last = SlotId {
            slot: crate::slot::SLOT_LIMIT - 1,
            generation: 1,
        };
        s.layout.depends(last, false, true, &mut j).unwrap();
        s.layout.depends(last, true, false, &mut j).unwrap();
    }
    let body = BodyFont::from_points(20.).unwrap();
    s.resize_session(&[top], space, body).unwrap();
    let counted = s.layout.counters();
    (counted.restyle_visits, counted.named_reads)
}

/// A body change finds the named boxes by the pages of slots that hold one, and the
/// words it reads to find them are counted beside its restyle visits. With one named
/// box among ten it reads one word and visits the root, the eight texts that inherit
/// the body and the named box; after a named box has lived in the last of the
/// session's 65,536 slots and gone, the count is the same and not the 1,024 words
/// of the set. A root that is itself named is restyled once, as a root.
#[cfg(debug_assertions)]
#[test]
fn a_body_change_reads_the_pages_that_hold_a_named_box_and_no_root_twice() {
    assert_eq!(crate::slot::SLOT_LIMIT, 65_536);
    assert_eq!(body_change(false, false), (10, 1), "ten slots");
    assert_eq!(body_change(true, false), (10, 1), "the last slot freed");
    assert_eq!(body_change(false, true), (1, 1), "a named root");
}

/// The set of named boxes reaches the session's slot limit: the box in the last slot
/// the session can address is marked and unmarked, each mark journaled by its slot,
/// and the set holds a word for each page of slots and no more. The set is made and
/// grows through the named styles' link: a seam without it marks nothing.
#[test]
fn a_named_style_in_the_last_slot_is_marked() {
    let mut seam = LayoutSeam::default();
    let mut j = TxnJournal::default();
    let last = SlotId {
        slot: crate::slot::SLOT_LIMIT - 1,
        generation: 1,
    };
    let read = |seam: &LayoutSeam, page: usize| {
        let held = seam.named.as_deref()?;
        let (word, pages) = held.read(page);
        Some((word, pages.to_vec()))
    };
    let unlinked = seam.depends(last, false, true, &mut j);
    assert_eq!(
        (unlinked, read(&seam, 0)),
        (Err(CoreFault::InvalidPlan), None)
    );
    seam.link(named::FontColumn::default(), Some(named::NAMED_STYLES));
    assert_eq!(seam.depends(last, false, true, &mut j), Ok(()));
    let pages = (crate::slot::SLOT_LIMIT / u64::BITS) as usize;
    let listed = Vec::from([pages as u32 - 1]);
    let ends = (read(&seam, pages - 1), read(&seam, pages));
    let marked = Some((Some(1 << 63), listed.clone()));
    assert_eq!(ends, (marked.clone(), Some((None, listed))));
    assert_eq!(seam.depends(last, true, true, &mut j), Ok(()));
    assert_eq!(read(&seam, pages - 1), marked);
    assert_eq!(seam.depends(last, true, false, &mut j), Ok(()));
    assert!((0..pages).all(|page| read(&seam, page) == Some((Some(0), Vec::new()))));
}

#[test]
fn select_control_accepts_option_children_while_other_form_controls_stay_leaves() {
    assert!(LayoutKind::Select.accepts_child(LayoutKind::Container));
    assert!(LayoutKind::Select.accepts_child(LayoutKind::Text));
    assert!(!LayoutKind::Checkbox.accepts_child(LayoutKind::Text));
    assert!(!LayoutKind::Range.accepts_child(LayoutKind::Container));
}

/// A repeated box publishes one run of style bindings. Splitting the run
/// after each declaration is the eager path the work bound must catch.
#[test]
fn repeated_style_run_uses_one_cascade_and_refuses_bad_values() {
    use crate::{
        keyed::{instances::Instances, tree::publish_fields},
        scene_delta::{Field, Operand},
    };
    let mut s = CoreSession::new(5);
    s.set_layout_driver(Some(Box::new(MockDriver::default())));
    let id = s
        .turn(|t| {
            t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(6400, 6400),
                StyleSite::default(),
            )
        })
        .unwrap();
    let empty = Instances::<f64>::default();
    let fields = |height| {
        alloc::vec![
            (Field::Style(StylePropId::WIDTH, true), Some(34.0)),
            (Field::Style(StylePropId::HEIGHT, true), Some(height)),
            (Field::Style(StylePropId::PAD_TOP, true), Some(2.0)),
        ]
    };
    let apply = |field: Field, t: &mut crate::Turn<'_>, id, v: Option<&f64>| {
        field.publish(
            t,
            &mut Default::default(),
            id,
            v.copied().map(Operand::Number),
            &[],
        )
    };
    let mut live = Instances::default();
    // A non-style field between two runs can observe the first run.
    let mut split = fields(7.0);
    split[0].1 = Some(19.0);
    split[2].1 = Some(3.0);
    split.insert(2, (Field::Text, None));
    split.push((Field::Style(StylePropId::PAD_LEFT, true), Some(0.0)));
    let observed = core::cell::Cell::new(false);
    s.turn(|t| {
        publish_fields(
            t,
            id,
            split,
            &empty,
            &mut Instances::default(),
            f64::eq,
            |field, t, id, v| {
                if field != Field::Text {
                    return apply(field, t, id, v);
                }
                let row = t.session.layout.style(id).unwrap();
                assert_eq!(row.height, StyleValue::Length(7 * 64));
                assert_ne!(row.padding[0], StyleValue::Length(3 * 64));
                observed.set(true);
                Ok(())
            },
        )
    })
    .unwrap();
    assert!(observed.get());
    #[cfg(debug_assertions)]
    assert_eq!(s.layout_counters().restyle_visits, 2);
    s.turn(|t| publish_fields(t, id, fields(12.0), &empty, &mut live, f64::eq, apply))
        .unwrap();
    let committed = s.layout.style(id).unwrap().clone();
    assert_eq!(committed.width, StyleValue::Length(34 * 64));
    assert_eq!(committed.height, StyleValue::Length(12 * 64));
    assert_eq!(committed.padding[0], StyleValue::Length(2 * 64));
    #[cfg(debug_assertions)]
    assert_eq!(s.layout_counters().restyle_visits, 1);
    let mut next = live.clone();
    s.turn(|t| publish_fields(t, id, fields(12.0), &live, &mut next, f64::eq, apply))
        .unwrap();
    #[cfg(debug_assertions)]
    assert_eq!(s.layout_counters().restyle_visits, 0);
    let mut bad = fields(f64::NAN);
    bad[0].1 = Some(71.0);
    assert!(s
        .turn(|t| publish_fields(t, id, bad, &live, &mut next, f64::eq, apply))
        .is_err());
    assert_eq!(*s.layout.style(id).unwrap(), committed);
    s.turn(|t| publish_fields(t, id, fields(14.0), &live, &mut next, f64::eq, apply))
        .unwrap();
    assert_eq!(
        s.layout.style(id).unwrap().height,
        StyleValue::Length(14 * 64)
    );
}

#[test]
fn repeated_rows_compute_only_distinct_adjacent_styles() {
    use crate::{
        keyed::{instances::Instances, text::Row, tree},
        scene_delta::{Field, Operand},
    };
    use alloc::{format, vec};

    fn render(count: usize, varying: bool) -> usize {
        let mut s = CoreSession::new(17);
        s.set_layout_driver(Some(Box::new(MockDriver::default())));
        let width = |i| if varying { 20. + i as f64 } else { 20. };
        let height = |i| if i == 3 { 12. } else { 9. };
        let rows = (0..count)
            .map(|i| tree::Node {
                row: Row {
                    key: format!("row{i}"),
                    text: None,
                    test_id: None,
                },
                declaration: 4,
                kind: LayoutKind::Container,
                fields: vec![
                    (Field::Style(StylePropId::WIDTH, true), Some(width(i))),
                    (Field::Style(StylePropId::HEIGHT, true), Some(height(i))),
                ],
                children: vec![],
            })
            .collect();
        let parent = s
            .turn(|t| {
                let p = t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(64000, 64000),
                    StyleSite::default(),
                )?;
                tree::reconcile(
                    t,
                    p,
                    rows,
                    &Instances::default(),
                    &mut Instances::default(),
                    |_| "",
                    f64::eq,
                    |field, t, id, v| {
                        field.publish(
                            t,
                            &mut Default::default(),
                            id,
                            v.copied().map(Operand::Number),
                            &[],
                        )
                    },
                )?;
                Ok(p)
            })
            .unwrap();
        for (i, id) in s.collection(parent).unwrap().iter().enumerate() {
            let row = s.layout.row(id).unwrap();
            let style = row.style.get();
            assert_eq!(style.width, StyleValue::Length(width(i) as i32 * 64));
            assert_eq!(style.height, StyleValue::Length(height(i) as i32 * 64));
            assert_eq!(row.rect.height, height(i) as i32 * 64);
        }
        s.layout.recomputed
    }
    for n in [12, 120] {
        let cold = render(n, true);
        assert_eq!(cold, n);
        let runs = render(n, false);
        // The first row, the height change and its reversal, and the last-child state.
        assert_eq!(runs, 4, "{n} nodes required {runs} cascades");
    }
}

#[test]
fn a_shared_style_keeps_its_own_inheritance_and_rollback() {
    use crate::Turn;
    let mut s = CoreSession::new(18);
    s.set_layout_driver(Some(Box::new(MockDriver::default())));
    let color = |n| Some(StyleOperand::Value(StyleValue::Color(n)));
    let blue = 0x0000ffff;
    let red = 0xff0000ff;
    let site = StyleSite::new(
        StyleIr::compile(&[StyleRule {
            selector: Selector {
                hover: true,
                ..Default::default()
            },
            specificity: 1,
            order: 0,
            property: StylePropId::COLOR,
            operand: color(blue).unwrap(),
        }])
        .unwrap(),
    );
    let run = |t: &mut Turn<'_>, id, peer, n| {
        t.with_style_run(id, peer, 2, |t| {
            let len = |x| Some(StyleOperand::Value(StyleValue::Length(x)));
            t.set_style_value(id, StylePropId::HEIGHT, len(n))?;
            t.set_style_value(id, StylePropId::WIDTH, len(640))
        })
    };
    let (left, right, a, b, child) = s
        .turn(|t| {
            let mount = |t: &mut Turn<'_>, parent, site| {
                t.layout_node(
                    "",
                    parent,
                    LayoutKind::Container,
                    Constraints::new(6400, 6400),
                    site,
                )
            };
            let left = mount(t, None, StyleSite::default())?;
            let right = mount(t, None, StyleSite::default())?;
            let a = mount(t, Some(left), site.clone())?;
            let b = mount(t, Some(right), site)?;
            let child = mount(t, Some(b), StyleSite::default())?;
            run(t, a, None, 128)?;
            let before = t.session.layout.recomputed;
            run(t, b, Some(a), 128)?;
            assert_eq!(before, t.session.layout.recomputed);
            Ok((left, right, a, b, child))
        })
        .unwrap();
    let previous = s.layout.row(b).unwrap().clone();
    let refused = s.turn(|t| {
        run(t, a, None, 256)?;
        run(t, b, Some(a), 256)?;
        t.set_style_value(b, StylePropId::WIDTH, color(red))
    });
    assert!(refused.is_err());
    assert_eq!(&previous, s.layout.row(b).unwrap());

    // Equal declarations and values cannot mask a different inherited color.
    s.turn(|t| {
        t.set_style_value(right, StylePropId::COLOR, color(red))?;
        run(t, a, None, 384)?;
        run(t, b, Some(a), 384)
    })
    .unwrap();
    assert_ne!(s.layout.style(a).unwrap().color, red);
    assert_eq!(s.layout.style(child).unwrap().color, red);
    // Equal parent styles cannot hide a different selector state.
    s.turn(|t| {
        t.set_style_value(left, StylePropId::COLOR, color(red))?;
        t.selector_state(b, StateChange::Hover(true))?;
        run(t, a, None, 512)?;
        run(t, b, Some(a), 512)
    })
    .unwrap();
    assert_eq!(s.layout.style(a).unwrap().color, red);
    assert_eq!(s.layout.style(child).unwrap().color, blue);
    assert_eq!(s.layout.row(b).unwrap().rect.height, 512);

    s.turn(|t| {
        t.selector_state(b, StateChange::Hover(false))?;
        run(t, a, None, 640)?;
        let stale = SlotId {
            generation: a.generation + 1,
            ..a
        };
        let before = t.session.layout.recomputed;
        run(t, b, Some(stale), 640)?;
        assert_eq!(t.session.layout.recomputed, before + 1);
        // Now both slots are live and hovered, but only one has a hover rule.
        t.set_layout_style(b, StyleSite::default())?;
        for id in [a, b] {
            t.selector_state(id, StateChange::Hover(true))?;
        }
        run(t, a, None, 768)?;
        run(t, b, Some(a), 768)
    })
    .unwrap();
    assert_eq!(s.layout.style(a).unwrap().color, blue);
    assert_eq!(s.layout.style(child).unwrap().color, red);
}

fn rows(s: &CoreSession, p: SlotId) -> Vec<SlotId> {
    s.collection(p).unwrap().iter().collect()
}

fn rendered(s: &CoreSession, p: SlotId) -> Vec<SlotId> {
    let order = s.reader().child_order(p);
    (0..order.len()).map(|i| order.get(i).unwrap()).collect()
}

fn declared_branches() -> (CoreSession, SlotId, SlotId, SlotId) {
    use crate::keyed::{instances::Instances, text::Row, tree, KeyedEdit, KeyedReceipt};
    use alloc::{string::String, vec};

    let node = |children: Vec<tree::Node<String>>| tree::Node {
        row: Row {
            key: "same".into(),
            text: None,
            test_id: None,
        },
        declaration: 0,
        kind: LayoutKind::Container,
        fields: vec![],
        children,
    };
    let mut s = CoreSession::new(31);
    s.set_layout_driver(Some(Box::new(MockDriver::default())));
    let parent = s
        .turn(|t| {
            let p = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(64000, 64000),
                StyleSite::default(),
            )?;
            tree::attach(t, p)?;
            let branch = node((0..40).map(|_| node(vec![node(vec![])])).collect());
            tree::reconcile(
                t,
                p,
                vec![branch, node(vec![])],
                &Instances::default(),
                &mut Instances::default(),
                String::as_str,
                String::eq,
                |_, _, _, _| unreachable!(),
            )?;
            Ok(p)
        })
        .unwrap();
    let revision = s.take_revision().unwrap();
    s.acknowledge(revision.epoch).unwrap();
    let roots = rows(&s, parent);
    // A pending move and a static sibling change the order to clear before the next take.
    let first = rows(&s, roots[0])[0];
    let sibling = s
        .turn(|t| {
            let layout = &t.session.layout;
            let before = layout.output_reads.get();
            assert_eq!(t.declaration(first), Some(0));
            assert_eq!(t.document_order(first)?, [0, 0]);
            assert_eq!(
                layout.output_reads.get(),
                before,
                "read style for row identity"
            );
            assert_eq!(layout.output(first).unwrap().parent, Some(roots[0]));
            assert_eq!(layout.output_reads.get(), before + 1);
            t.apply_keyed(KeyedReceipt {
                base: t.collection(roots[0]).unwrap().base(),
                edits: vec![KeyedEdit::Move {
                    id: first,
                    dest_after_removal: 39,
                }],
            })?;
            t.layout_node(
                "kept",
                Some(roots[0]),
                LayoutKind::Text,
                Constraints::default(),
                StyleSite::default(),
            )
        })
        .unwrap();
    (s, parent, first, sibling)
}

#[test]
fn retiring_a_declared_branch_visits_its_children_without_matching_their_keys() {
    use crate::keyed::{KeyedEdit, KeyedReceipt};
    use alloc::vec;
    let (mut s, parent, first, sibling) = declared_branches();
    let roots = rows(&s, parent);
    let children = rows(&s, roots[0]);
    assert_eq!(children.last(), Some(&first));
    let leaves: Vec<_> = children.iter().map(|&id| rows(&s, id)[0]).collect();
    s.turn(|t| t.set_local_count(parent, roots[1], 23)).unwrap();
    let delete = KeyedReceipt {
        base: s.collection(parent).unwrap().base(),
        edits: vec![KeyedEdit::Delete(roots[0])],
    };
    let refused = s.turn(|t| {
        t.apply_keyed(delete.clone())?;
        t.apply_keyed(delete.clone())
    });
    assert_eq!(
        refused,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::StaleBase
        )))
    );
    assert_eq!(rendered(&s, parent), roots);
    let mut mixed = children.clone();
    mixed.push(sibling);
    assert_eq!(rendered(&s, roots[0]), mixed);
    assert_eq!(rows(&s, parent), roots);
    assert_eq!(rows(&s, roots[0]), children);
    for (&child, &leaf) in children.iter().zip(&leaves) {
        assert_eq!(rows(&s, child), [leaf]);
        assert!(s.reader().get(leaf).is_some());
    }
    let before = s.table_work().read().keys_compared;
    s.turn(|t| {
        let before = t.session.layout.output_reads.get();
        t.apply_keyed(delete)?;
        assert_eq!(t.declaration(first), None);
        assert_eq!(t.document_order(first), Err(CoreFault::StaleSlot));
        assert_eq!(
            t.session.layout.output_reads.get(),
            before,
            "read style for row retirement"
        );
        let scratch = &t.session.scratch;
        let retired = scratch.writes.iter().filter_map(|w| match w {
            crate::journal::Write::Remove(id) => Some(*id),
            _ => None,
        });
        let branch = children
            .iter()
            .zip(&leaves)
            .flat_map(|(&child, &leaf)| [child, leaf]);
        assert!(retired.eq([roots[0]].into_iter().chain(branch)));
        let edits: Vec<_> = scratch
            .splices
            .iter()
            .filter(|b| b.parent == roots[0])
            .flat_map(|b| &b.edits)
            .collect();
        assert_eq!(edits.len(), 1, "the retiring parent needs one child splice");
        assert!(matches!(edits[0], crate::splices::SpliceEdit::Replace {
            index: 0, remove: 41, insert
        } if insert.is_empty()));
        Ok(())
    })
    .unwrap();
    assert_eq!(s.reader().get(sibling).unwrap().text, "kept");
    assert!(rendered(&s, roots[0]).is_empty());
    assert_eq!(rendered(&s, parent), [roots[1]]);
    assert_eq!(rows(&s, parent), [roots[1]]);
    assert_eq!(
        s.collection(parent)
            .unwrap()
            .row(roots[1])
            .unwrap()
            .local_count,
        23
    );
    assert!(s.reader().get(roots[1]).is_some());
    for id in [roots[0]].into_iter().chain(children).chain(leaves) {
        assert!(s.reader().get(id).is_none());
        assert!(s.collection(id).is_none());
    }
    assert_eq!(s.table_work().read().keys_compared - before, 0);
}

#[test]
fn nested_row_deletions_check_each_slot_and_cut_only_contiguous_runs() {
    use crate::keyed::{KeyedEdit, KeyedReceipt};
    use crate::splices::SpliceEdit;

    let (mut s, root, _, tail) = declared_branches();
    let p = rows(&s, root)[0];
    let before = rows(&s, p);
    let old = rendered(&s, p);
    assert_eq!(&old[..40], before);
    let receipt = KeyedReceipt {
        base: s.collection(p).unwrap().base(),
        edits: before[1..35]
            .iter()
            .chain(&before[36..])
            .copied()
            .map(KeyedEdit::Delete)
            .collect(),
    };
    let refused = s.turn(|t| {
        t.apply_keyed(receipt.clone())?;
        t.apply_keyed(receipt.clone())
    });
    assert_eq!(
        refused,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::StaleBase
        )))
    );
    assert_eq!(rows(&s, p), before);
    assert_eq!(rendered(&s, p), old);

    s.turn(|t| {
        t.apply_keyed(receipt)?;
        let batches: Vec<_> = t
            .session
            .scratch
            .splices
            .iter()
            .filter(|b| b.parent == p)
            .collect();
        assert_eq!(batches.len(), 1, "nested removals split their parent order");
        let mut edits = batches[0].edits.iter();
        for (at, run) in [(1, &before[1..35]), (2, &before[36..])] {
            for (n, id) in run.iter().enumerate() {
                assert!(
                    matches!(edits.next(), Some(SpliceEdit::Require {index, handle})
                    if *index == at + n as u32 && handle == id)
                );
            }
            assert!(
                matches!(edits.next(), Some(SpliceEdit::Replace {index, remove, insert})
                if *index == at && *remove as usize == run.len() && insert.is_empty())
            );
        }
        assert!(edits.next().is_none());
        Ok(())
    })
    .unwrap();
    assert_eq!(rows(&s, p), [before[0], before[35]]);
    assert_eq!(rendered(&s, p), [before[0], before[35], tail]);
}

#[test]
fn retained_offsets_match_full_cascades_and_restore_on_refusal() {
    let mut s = CoreSession::new(17);
    s.set_layout_driver(Some(Box::new(MockDriver::default())));
    let id = s
        .turn(|t| {
            t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(6400, 6400),
                StyleSite::default(),
            )
        })
        .unwrap();
    let px = |v| Some(StyleOperand::Value(StyleValue::Length(v)));
    let move_to = |t: &mut crate::Turn<'_>, x, y| {
        t.with_style_run(id, None, 2, |t| {
            t.set_style_value(id, StylePropId::LEFT, px(x))?;
            t.set_style_value(id, StylePropId::TOP, px(y))
        })
    };
    s.turn(|t| move_to(t, 90, 25)).unwrap();
    let initial = s.layout.style(id).unwrap().clone();
    let before = s.layout.recomputed;
    s.turn(|t| move_to(t, -31, 17)).unwrap();
    let retained = s.layout.style(id).unwrap().clone();
    assert_ne!(initial, retained);
    assert_eq!(s.layout.recomputed, before);
    // Seed the same edit outside the block. Each setter runs the full cascade.
    s.turn(|t| {
        t.set_style_value(id, StylePropId::LEFT, px(90))?;
        t.set_style_value(id, StylePropId::TOP, px(25))
    })
    .unwrap();
    assert_eq!(*s.layout.style(id).unwrap(), initial);
    assert_eq!(s.layout.recomputed, before + 2);
    s.turn(|t| {
        t.set_style_value(id, StylePropId::LEFT, px(-31))?;
        t.set_style_value(id, StylePropId::TOP, px(17))
    })
    .unwrap();
    assert_eq!(*s.layout.style(id).unwrap(), retained);
    assert!(s.turn(|t| move_to(t, 32, i32::MIN)).is_err());
    assert_eq!(*s.layout.style(id).unwrap(), retained);
    let refused = s.turn(|t| {
        move_to(t, 7, 22)?;
        Err::<(), _>(CoreFault::BudgetExceeded)
    });
    assert!(refused.is_err());
    assert_eq!(*s.layout.style(id).unwrap(), retained);
    let before = s.layout.recomputed;
    s.turn(|t| {
        t.with_style_run(id, None, 3, |t| {
            t.set_style_value(id, StylePropId::LEFT, None)?;
            t.set_style_value(id, StylePropId::TOP, px(50))?;
            t.set_style_value(id, StylePropId::WIDTH, px(37))
        })
    })
    .unwrap();
    assert_eq!(s.layout.recomputed, before + 1);
    let final_style = s.layout.style(id).unwrap();
    assert_eq!(final_style.insets[3], StyleValue::Auto);
    assert_eq!(final_style.width, StyleValue::Length(37));
}

#[test]
fn retaining_a_driver_copy_requires_the_complete_style() {
    use alloc::rc::Rc;

    let retained = Rc::new(ComputedStyle::default());
    let mut painted = retained.as_ref().clone();
    painted.color ^= 1;
    assert!(painted.layout_equal(&retained));
    let actual = StoredStyle::new(painted.clone(), Some(retained.clone())).unwrap();
    assert_eq!(actual.get(), &painted);
    let standalone = StoredStyle::new(painted.clone(), None).unwrap();
    assert_eq!(standalone.get(), &painted);
    let matching = StoredStyle::new(retained.as_ref().clone(), Some(retained.clone())).unwrap();
    assert!(core::ptr::eq(matching.get(), retained.as_ref()));
}

#[test]
fn a_single_line_editor_is_distinct_from_equal_label_and_text_area_samples() {
    let platform = points::PlatformText(alloc::rc::Rc::new(|r| {
        assert_eq!(r.text, FIELD_SAMPLES[0]);
        let height = match (r.field, r.single_line_field) {
            (false, false) => 20.,
            (true, false) => 21.,
            (true, true) => 22.,
            (false, true) => panic!("a label became a field"),
        };
        [96., height, 15.]
    }));
    for (kind, height) in [
        (LayoutKind::Field, 22),
        (LayoutKind::Text, 20),
        (LayoutKind::TextArea, 21),
        (LayoutKind::Field, 22),
    ] {
        let font = MeasureFont {
            size: font_size(kind, &ComputedStyle::default()),
            typography: None,
            runs: None,
        };
        let (answer, _) = platform
            .unwrapped(FIELD_SAMPLES[0], font, i32::MAX)
            .unwrap();
        assert_eq!(answer.height, height * 64);
    }
}

#[test]
fn compact_inline_sharing_and_compact_slot_preserve_semantics() {
    use crate::slot::{CompactSlot, SLOT_LIMIT};

    assert_eq!(CompactSlot::NONE.get(), None);
    for id in [
        SlotId::initial(0),
        SlotId::initial(42),
        SlotId {
            slot: SLOT_LIMIT - 1,
            generation: 7,
        },
    ] {
        let packed = CompactSlot::some(id);
        assert!(packed.is_some());
        assert_eq!(packed.get(), Some(id));
        assert_eq!(CompactSlot::from_option(Some(id)), packed);
    }
    assert_eq!(CompactSlot::from_option(None), CompactSlot::NONE);

    let mut a = InlineStyle::default();
    let mut b = InlineStyle::default();
    let w = StyleOperand::binding(StyleValue::Length(120 * 64), true);
    let h = StyleOperand::binding(StyleValue::Length(44 * 64), true);
    assert!(a.set(StylePropId::WIDTH, Some(w), 1).unwrap());
    assert!(a.set(StylePropId::HEIGHT, Some(h), 1).unwrap());
    assert!(b.set(StylePropId::WIDTH, Some(w), 1).unwrap());
    assert!(b.set(StylePropId::HEIGHT, Some(h), 1).unwrap());
    a.share_with(&mut b);
    assert_eq!(a, b);
    assert!(matches!(
        (&a, &b),
        (InlineStyle::Shared(x), InlineStyle::Shared(y)) if alloc::rc::Rc::ptr_eq(x, y)
    ));
    let w2 = StyleOperand::binding(StyleValue::Length(200 * 64), true);
    assert!(a.set(StylePropId::WIDTH, Some(w2), 1).unwrap());
    assert_eq!(a.get(StylePropId::WIDTH), Some(w2));
    assert_eq!(b.get(StylePropId::WIDTH), Some(w));
    assert_eq!(b.get(StylePropId::HEIGHT), Some(h));
    assert!(a.set(StylePropId::WIDTH, None, 1).unwrap());
    assert!(a.set(StylePropId::HEIGHT, None, 1).unwrap());
    assert!(a.is_empty());
}

#[test]
fn mount_memo_tracks_insets_and_invalidates_on_env_change_and_rollback() {
    let mut session = crate::CoreSession::new(72);
    session.set_layout_driver(Some(Box::new(MockDriver::default())));
    enable_layout_env(
        &mut session,
        LayoutEnv {
            viewport: [400.0, 800.0],
            safe_area: [20.0, 0.0, 0.0, 0.0],
            ..LayoutEnv::default()
        },
    );
    let inset_site = StyleSite::new(
        StyleIr::compile(&[StyleRule {
            selector: Default::default(),
            specificity: 1,
            order: 0,
            property: StylePropId::PAD_TOP,
            operand: StyleOperand::Value(StyleValue::Inset(InsetLength {
                edge: 0,
                adjustment: 4 * 64,
            })),
        }])
        .unwrap(),
    );

    let (a, b, c) = session
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(400 * 64, 800 * 64),
                Default::default(),
            )?;
            let a = t.layout_node(
                "",
                Some(root),
                LayoutKind::Container,
                Constraints::default(),
                inset_site.clone(),
            )?;
            assert!(t.session.layout.styles.iter().any(|entry| {
                entry
                    .memo
                    .is_some_and(|key| key.site == inset_site.ptr_key())
            }));
            let b = t.layout_node(
                "",
                Some(root),
                LayoutKind::Container,
                Constraints::default(),
                inset_site.clone(),
            )?;
            t.set_safe_area([40 * 64, 0, 0, 0])?;
            let c = t.layout_node(
                "",
                Some(root),
                LayoutKind::Container,
                Constraints::default(),
                inset_site.clone(),
            )?;
            Ok((a, b, c))
        })
        .unwrap();

    let expected = StyleValue::Length((40 + 4) * 64);
    for id in [a, b, c] {
        assert_eq!(session.computed_style(id).unwrap().padding[0], expected);
    }

    let refused = session.turn(|t| {
        t.set_safe_area([10 * 64, 0, 0, 0])?;
        Err::<(), _>(CoreFault::InvalidPlan)
    });
    assert_eq!(
        refused,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::InvalidPlan
        )))
    );
    for id in [a, b, c] {
        assert_eq!(session.computed_style(id).unwrap().padding[0], expected);
    }
}
