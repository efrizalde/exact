#[path = "support/interim_plan.rs"]
mod interim_plan;
use interim_plan::INTERIM_TEXT_PLAN;
extern crate alloc;
use exact_core as engine;
use exact_core::{layout_seam::*, style_ir::*, vm::*, CoreFault, CoreSession, CoreVerdict, SlotId};
#[path = "layout_seam/font_range.rs"]
mod font_range;
#[path = "layout_seam/limits.rs"]
mod limits;
#[path = "layout_seam/seeds.rs"]
mod seeds;

#[cfg(debug_assertions)]
#[test]
fn same_height_title_dirties_list() {
    let counts = seeds::edit_list(|_| Ok(()));
    assert!(seeds::isolated(counts), "{counts:?}");
}

fn property(p: StylePropId, v: StyleValue) -> StyleRule {
    StyleRule {
        selector: Selector::default(),
        specificity: 1,
        order: 0,
        property: p,
        operand: StyleOperand::Value(v),
    }
}
fn observed(s: &CoreSession, id: SlotId) -> LayoutOutput {
    s.reader().get(id).unwrap().layout.unwrap()
}

#[test]
fn compiled_plan_styles_reach_published_geometry_and_invalid_reload_is_atomic() {
    let mut dynamic = property(StylePropId::HEIGHT, StyleValue::Length(3200));
    dynamic.selector.focus = true;
    dynamic.order = 2;
    let style = StyleIr::compile(&[
        property(
            StylePropId::WIDTH,
            StyleValue::Calc(CalcExpr {
                length: -64,
                basis_points: 5000,
            }),
        ),
        property(StylePropId::HEIGHT, StyleValue::Length(1024)),
        dynamic,
    ])
    .unwrap();
    let bytes = compile_layout_plan(
        INTERIM_TEXT_PLAN,
        &text_opcode_table(),
        &[LayoutDescriptor {
            kind: LayoutKind::Text,
            parent: None,
            space: Constraints::new(12800, 6400),
            style: &style,
        }],
    )
    .unwrap();
    let mut s = CoreSession::new(3);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    s.boot_plan(&bytes).unwrap();
    let node = s.reader().node_at(0).unwrap();
    let initial = node.layout.unwrap();
    assert_eq!(
        initial.rect,
        Rect {
            x: 0,
            y: 0,
            width: 6336,
            height: 1024
        }
    );
    let held = s.reader();
    let rev = s.take_revision().unwrap();
    let encoded = rev.delta.encode().unwrap();
    assert_eq!(encoded[0], 4);
    s.acknowledge(rev.epoch).unwrap();
    s.turn(|t| {
        t.selector_state(node.id, StateChange::Focus(true))?;
        t.into_view(|q| {
            assert_eq!(q.layout(node.id)?.rect.height, 3200);
            Ok(())
        })
    })
    .unwrap();
    assert_eq!(held.get(node.id).unwrap().layout, Some(initial));
    let rev = s.take_revision().unwrap();
    assert_eq!(rev.delta.records().count(), 1);
    let encoded = rev.delta.encode().unwrap();
    assert_eq!(encoded[0], 5);
    // Header, text, parent handle, x, y, width, then height.
    let pos = 13 + "Hello world".len() + 8 + 12;
    assert_eq!(encoded[pos..pos + 4], 3200i32.to_le_bytes());
    #[cfg(debug_assertions)]
    assert_eq!(s.counters().published_bytes as usize, encoded.len() * 2 + 4);
    let epoch = s.reader().epoch();
    let mut bad = bytes.clone();
    let start = bad.windows(4).position(|m| m == b"SIR1").unwrap();
    bad[start + 3] = b'2';
    assert_eq!(
        s.reload_plan(&bad),
        Err(CoreVerdict::InvalidPlan(CoreFault::MalformedStyle))
    );
    assert_eq!(s.reader().epoch(), epoch);
    assert_eq!(observed(&s, node.id).rect.height, 3200);
}

#[test]
fn refused_query_restores_cache_and_next_ordinary_layout() {
    let mut s = CoreSession::new(1);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let mut control = CoreSession::new(2);
    control.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (root, rows) = seeds::list(&mut s, 3);
    seeds::list(&mut control, 3);
    let before = s.reader();
    seeds::refuse(&mut s, rows[1], |_| {});
    #[cfg(debug_assertions)]
    assert!(s.layout_counters().rollback_records_replayed >= 3);
    assert_eq!(s.reader().epoch(), before.epoch());
    for id in [root, rows[0], rows[1], rows[2]] {
        assert_eq!(s.reader().get(id), before.get(id));
        assert_eq!(
            s.turn(|t| t.into_view(|q| q.layout(id))).unwrap(),
            observed(&control, id)
        );
        #[cfg(debug_assertions)]
        assert_eq!(s.layout_counters().nodes_measured, 0);
    }
    for engine in [&mut s, &mut control] {
        let pending = engine.take_revision().unwrap();
        engine.acknowledge(pending.epoch).unwrap();
        engine
            .turn(|t| t.set_text(rows[1], "longer than the available space"))
            .unwrap();
    }
    #[cfg(debug_assertions)]
    assert_eq!(s.layout_counters(), control.layout_counters());
    assert_eq!(
        s.take_revision().unwrap().delta.encode(),
        control.take_revision().unwrap().delta.encode()
    );
    assert_eq!(
        s.computed_style(rows[1]).as_deref(),
        control.computed_style(rows[1]).as_deref()
    );
}

#[test]
fn independent_detail_change_visits_no_covered_rows() {
    let mut s = CoreSession::new(4);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (_, rows) = seeds::list(&mut s, 10_000);
    let detail = s
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(1024, 2048),
                StyleSite::default(),
            )?;
            t.layout_node(
                "a",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                StyleSite::default(),
            )
        })
        .unwrap();
    let before = observed(&s, rows[9999]);
    s.turn(|t| t.set_text(detail, "now wraps")).unwrap();
    #[cfg(debug_assertions)]
    {
        // The text and its root, whose height follows it, and the root's viewport,
        // which places a root whose size changed: three boxes, one of them laid out
        // from the top, and a visit from each container to its one child.
        let counts = s.layout_counters();
        assert_eq!(
            (
                counts.nodes_measured,
                counts.containers_laid_out,
                counts.child_visits
            ),
            (3, 1, 2)
        );
    }
    assert_eq!(observed(&s, rows[9999]), before);
}

#[test]
fn outer_size_propagates_and_repositions_siblings() {
    let mut s = CoreSession::new(2);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (root, rows) = seeds::list(&mut s, 3);
    s.turn(|t| t.set_text(rows[1], "two\nlines")).unwrap();
    #[cfg(debug_assertions)]
    assert_eq!(s.layout_counters().containers_laid_out, 1);
    assert_eq!(observed(&s, root).rect.height, 4096);
    assert_eq!(observed(&s, rows[2]).rect.y, 3072);
    assert_eq!(observed(&s, rows[0]).rect.y, 0);
    s.turn(|t| t.constrain_root(root, Constraints::new(512, 5000)))
        .unwrap();
    assert_eq!(observed(&s, rows[1]).rect.height, 8192);
    assert_eq!(observed(&s, rows[2]).rect.y, 9216);
}

#[test]
fn intrinsic_horizontal_flex_uses_actual_content_constraints() {
    use std::{cell::RefCell, rc::Rc};
    struct Instrument(Rc<RefCell<Vec<i32>>>);
    impl GridMeasure for Instrument {
        fn measure(
            &self,
            text: &str,
            _: MeasureFont<'_>,
            width: i32,
        ) -> Result<Measurement, CoreFault> {
            self.0.borrow_mut().push(width);
            Ok(Measurement {
                width: text.len() as i32 * 64,
                height: 64,
                baseline: 48,
            })
        }
    }
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut s = CoreSession::with_text_measurer(7, Box::new(Grid(Instrument(calls.clone()))));
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let style = StyleSite::new(
        StyleIr::compile(&[
            property(StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
            property(StylePropId::PADDING, StyleValue::Length(64)),
            property(StylePropId::BORDER, StyleValue::Length(32)),
            property(StylePropId::HEIGHT, StyleValue::Length(512)),
            property(StylePropId::GAP, StyleValue::Length(16)),
            property(StylePropId::ALIGN, StyleValue::Align(Align::Center)),
        ])
        .unwrap(),
    );
    let (root, a, b) = s
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(1024, 2048),
                style,
            )?;
            Ok((
                root,
                t.layout_node(
                    "aa",
                    Some(root),
                    LayoutKind::Text,
                    Constraints::default(),
                    StyleSite::default(),
                )?,
                t.layout_node(
                    "b",
                    Some(root),
                    LayoutKind::Text,
                    Constraints::default(),
                    StyleSite::default(),
                )?,
            ))
        })
        .unwrap();
    // CSS flex (LLP 1186) queries intrinsic max/min width, then finalizes at each item's
    // allocated main size (128 for "aa", 64 for "b"); the leaf asks the host at that
    // size and the line-fit allowance of one unit.
    assert!(calls.borrow().contains(&129) && calls.borrow().contains(&65));
    assert_eq!(
        observed(&s, a).rect,
        Rect {
            x: 96,
            y: 224,
            width: 128,
            height: 64
        }
    );
    assert_eq!(observed(&s, b).rect.x, 240);
    assert_eq!(observed(&s, root).baseline, 272);
    calls.borrow_mut().clear();
    s.turn(|t| t.set_text(a, "ab")).unwrap();
    assert!(calls.borrow().contains(&129));
    #[cfg(debug_assertions)]
    assert!(seeds::isolated(s.layout_counters()));
}
#[test]
fn baseline_alone_crosses_the_boundary_and_reaches_the_host() {
    struct Font;
    impl GridMeasure for Font {
        fn measure(
            &self,
            text: &str,
            _: MeasureFont<'_>,
            _: i32,
        ) -> Result<Measurement, CoreFault> {
            Ok(Measurement {
                width: 512,
                height: 1024,
                baseline: if text == "a" { 640 } else { 720 },
            })
        }
    }
    let mut s = CoreSession::with_text_measurer(13, Box::new(Grid(Font)));
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (root, rows) = seeds::list(&mut s, 3);
    let before = observed(&s, root);
    s.turn(|t| t.set_text(rows[0], "b")).unwrap();
    assert_eq!(observed(&s, root).rect, before.rect);
    assert_eq!((before.baseline, observed(&s, root).baseline), (640, 720));
    #[cfg(debug_assertions)]
    assert_eq!(s.layout_counters().containers_laid_out, 1);
}

#[test]
fn vertical_flex_compiles_gaps_and_hides_removed_flow_items() {
    let mut s = CoreSession::new(26);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let column = StyleSite::new(
        StyleIr::compile(&[
            property(StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
            property(
                StylePropId::FLEX_DIRECTION,
                StyleValue::FlexDirection(FlexDirection::Column),
            ),
            property(StylePropId::ALIGN, StyleValue::Align(Align::End)),
            property(StylePropId::GAP, StyleValue::Length(128)),
        ])
        .unwrap(),
    );
    let item = StyleSite::new(
        StyleIr::compile(&[
            property(StylePropId::WIDTH, StyleValue::Percent(5000)),
            StyleRule {
                selector: Selector {
                    hover: true,
                    ..Selector::default()
                },
                ..property(StylePropId::DISPLAY, StyleValue::Display(Display::None))
            },
        ])
        .unwrap(),
    );
    let (a, b) = s
        .turn(|t| {
            let p = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(4096, 8192),
                column,
            )?;
            Ok((
                t.layout_node(
                    "a",
                    Some(p),
                    LayoutKind::Text,
                    Constraints::default(),
                    item.clone(),
                )?,
                t.layout_node("b", Some(p), LayoutKind::Text, Constraints::default(), item)?,
            ))
        })
        .unwrap();
    assert_eq!(
        observed(&s, b).rect,
        Rect {
            x: 2048,
            y: 1152,
            width: 2048,
            height: 1024
        }
    );
    s.turn(|t| t.selector_state(a, StateChange::Hover(true)))
        .unwrap();
    assert_eq!(observed(&s, a).display, Display::None);
    assert_eq!(observed(&s, b).rect.y, 0);
}

#[test]
fn refusal_restores_child_membership_selectors_and_slot_generation() {
    let mut s = CoreSession::new(4);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let last = StyleSite::new(
        StyleIr::compile(&[StyleRule {
            selector: Selector {
                last_child: true,
                ..Selector::default()
            },
            ..property(StylePropId::COLOR, StyleValue::Color(99))
        }])
        .unwrap(),
    );
    let (root, rows) = seeds::list(&mut s, 2);
    s.turn(|t| t.set_layout_style(rows[1], last.clone()))
        .unwrap();
    let mut temporary = None;
    let result = s.turn(|t| {
        t.remove(rows[0])?;
        let id = t.layout_node(
            "c",
            Some(root),
            LayoutKind::Text,
            Constraints::default(),
            last.clone(),
        )?;
        temporary = Some(id);
        t.into_view(|q| {
            assert_ne!(q.computed_style(rows[1])?.color, 99);
            assert_eq!(q.layout(id)?.rect.y, 1024);
            Err::<(), _>(CoreFault::InvalidPlan)
        })
    });
    assert!(result.is_err());
    assert_eq!(s.computed_style(rows[1]).unwrap().color, 99);
    assert!(s.computed_style(temporary.unwrap()).is_none());
    let id = s
        .turn(|t| {
            t.layout_node(
                "d",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                last,
            )
        })
        .unwrap();
    assert_eq!(Some(id), temporary);
    assert_eq!(observed(&s, id).rect.y, 2048);
    assert_ne!(observed(&s, rows[1]).color, 99);
}

#[test]
fn host_measurer_can_drop_a_retained_text_handle() {
    use exact_core::scene_delta::TextNode;
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
        time::Instant,
    };

    #[derive(Default)]
    struct HostState {
        retained: RefCell<Option<TextNode>>,
        calls: Cell<usize>,
        bytes: Cell<usize>,
    }
    struct Host(Rc<HostState>);
    impl GridMeasure for Host {
        fn measure(
            &self,
            text: &str,
            font: MeasureFont<'_>,
            width: i32,
        ) -> Result<Measurement, CoreFault> {
            drop(self.0.retained.borrow_mut().take());
            self.0.calls.set(self.0.calls.get() + 1);
            self.0.bytes.set(self.0.bytes.get() + text.len());
            Monospace.measure(text, font, width)
        }
    }

    for n in [10, 100] {
        let host = Rc::new(HostState::default());
        let mut s = CoreSession::with_text_measurer(1, Box::new(Grid(Host(host.clone()))));
        s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
        let (retained, leaf) = s
            .turn(|t| {
                let retained = t.create_text("retained")?;
                for _ in 1..n {
                    t.create_text("other")?;
                }
                let leaf = t.layout_node(
                    "before",
                    None,
                    LayoutKind::Text,
                    Constraints::new(64000, 64000),
                    StyleSite::default(),
                )?;
                Ok((retained, leaf))
            })
            .unwrap();
        let first = s.take_revision().unwrap();
        s.acknowledge(first.epoch).unwrap();
        *host.retained.borrow_mut() = s.reader().get(retained);
        assert!(host.retained.borrow().is_some());
        let before = (host.calls.get(), host.bytes.get());
        let start = Instant::now();
        s.turn(|t| t.set_text(leaf, "after")).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(
            (host.calls.get() - before.0, host.bytes.get() - before.1),
            (1, 5)
        );
        println!("{n} retained rows, 1 measurement of 5 bytes in {elapsed:?}");
        assert!(host.retained.borrow().is_none());
        assert_eq!(s.reader().get(retained).unwrap().text, "retained");
        assert_eq!(s.reader().get(leaf).unwrap().text, "after");
        let second = s.take_revision().unwrap();
        assert_eq!(second.delta.records().count(), 1);
    }
}

#[test]
fn wide_flex_child_preserves_signed_right_edge_overflow() {
    use exact_core::scene_delta::NodeEdit;

    for (direction, x) in [(Direction::Ltr, 64), (Direction::Rtl, -320)] {
        let mut s = CoreSession::new(1);
        s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
        let row = StyleSite::new(
            StyleIr::compile(&[
                property(StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
                property(
                    StylePropId::FLEX_DIRECTION,
                    StyleValue::FlexDirection(FlexDirection::Row),
                ),
                property(StylePropId::DIRECTION, StyleValue::Direction(direction)),
                property(StylePropId::WIDTH, StyleValue::Length(640)),
                property(StylePropId::PADDING, StyleValue::Length(64)),
            ])
            .unwrap(),
        );
        let child = StyleSite::new(
            StyleIr::compile(&[
                property(StylePropId::WIDTH, StyleValue::Length(896)),
                property(StylePropId::SHRINK, StyleValue::Factor(0f32.to_bits())),
            ])
            .unwrap(),
        );
        let leaf = s
            .turn(|t| {
                let parent = t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(640, 6400),
                    row,
                )?;
                t.layout_node(
                    "wide",
                    Some(parent),
                    LayoutKind::Text,
                    Constraints::default(),
                    child,
                )
            })
            .unwrap();
        assert_eq!(observed(&s, leaf).rect.x, x, "{direction:?}");
        let revision = s.take_revision().unwrap();
        let published = revision
            .delta
            .records()
            .find_map(|(edit, _)| match edit {
                NodeEdit::Created(node) if node.id == leaf => node.layout,
                _ => None,
            })
            .unwrap();
        assert_eq!(
            (published.rect.x, published.rect.width),
            (x, 896),
            "{direction:?}"
        );
    }
}

#[test]
fn oversized_rtl_column_honors_signed_cross_axis_alignment() {
    for (align, x) in [(Align::End, 0), (Align::Center, -20 * 64)] {
        let mut s = CoreSession::new(1);
        s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
        let column = StyleSite::new(
            StyleIr::compile(&[
                property(StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
                property(
                    StylePropId::FLEX_DIRECTION,
                    StyleValue::FlexDirection(FlexDirection::Column),
                ),
                property(
                    StylePropId::DIRECTION,
                    StyleValue::Direction(Direction::Rtl),
                ),
                property(StylePropId::ALIGN, StyleValue::Align(align)),
            ])
            .unwrap(),
        );
        let child = StyleSite::new(
            StyleIr::compile(&[property(StylePropId::WIDTH, StyleValue::Length(140 * 64))])
                .unwrap(),
        );
        let leaf = s
            .turn(|t| {
                let parent = t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(100 * 64, 100 * 64),
                    column,
                )?;
                t.layout_node(
                    "wide",
                    Some(parent),
                    LayoutKind::Text,
                    Constraints::default(),
                    child,
                )
            })
            .unwrap();
        assert_eq!(observed(&s, leaf).rect.x, x, "{align:?}");
    }
}

#[test]
fn inherited_font_changes_within_one_grid_unit_remeasure_and_rollback() {
    let mut inputs = SessionInputs::from(1);
    inputs.driver = Some(exact_core_layout::driver_all_without_inline);
    inputs.measure = Some(std::rc::Rc::new(|r: &TextRequest<'_>| {
        [r.size, r.size, r.size]
    }));
    let mut s = inputs.session();
    let site = |factor: f32| {
        StyleSite::new(
            StyleIr::compile(&[property(
                StylePropId::FONT_SIZE,
                StyleValue::Factor(factor.to_bits()),
            )])
            .unwrap(),
        )
    };
    let (root, text) = s
        .turn(|turn| {
            let root = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(20480, 40960),
                site(1.00001),
            )?;
            let text = turn.layout_node(
                "label",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                StyleSite::default(),
            )?;
            Ok((root, text))
        })
        .unwrap();
    let held = s.reader();
    let before = observed(&s, text);
    s.turn(|turn| turn.set_layout_style(root, site(1.00002)))
        .unwrap();
    let after = observed(&s, text);
    assert_eq!(before.font_size, after.font_size);
    // LLP 1186 quantizes geometry to 1/64 px LayoutUnit, so sub-1/64-px font deltas
    // keep the same 16.0 px box while still tracking the precise font size and rolling back.
    assert_eq!(before.points()[3], 16.);
    assert_eq!(after.points()[3], 16.);
    assert_eq!(before.text.size(before.font_size), 16. * 1.00001);
    assert_eq!(after.text.size(after.font_size), 16. * 1.00002);
    assert_eq!(held.get(text).unwrap().layout, Some(before));
    let refused = s.turn(|turn| {
        turn.set_layout_style(root, site(1.00003))?;
        turn.into_view(|q| {
            q.layout(text)?;
            Err::<(), _>(CoreFault::BudgetExceeded)
        })
    });
    assert!(refused.is_err());
    assert_eq!(observed(&s, text), after);
}

/// A text whose size is a named style is measured at the kernel's size, weight and line
/// height for that style at the session's body, in every column of the metric table:
/// mounted at that body and resized to each other, as a root's child and below a box
/// that inherits nothing from the body. The bodies are every size the ramp gives a row
/// for (13 points on the Mac, 14 to 53 by content size category), 20, one between two
/// rows on the 1/64-point grid and one off each end of the ramp.
#[test]
fn a_named_style_is_measured_at_the_kernels_row_for_the_sessions_body() {
    use exact_kernel_style::style::{metrics::Column, relative};
    use std::{cell::RefCell, collections::BTreeMap, rc::Rc};
    let mut bodies = exact_kernel_style::TEXT_STYLE_BODIES.to_vec();
    bodies.extend([20., 17.515625, 6.5, 106.]);
    let size = |value| {
        StyleSite::new(StyleIr::compile(&[property(StylePropId::FONT_SIZE, value)]).unwrap())
    };
    let space = Constraints::new(320 * 64, 640 * 64);
    let mut failures = Vec::new();
    for column in [Column::Web, Column::Ios, Column::Mac, Column::Neutral] {
        for id in 0..exact_kernel_style::TEXT_STYLES.len() as u8 {
            let name = exact_kernel_style::TEXT_STYLES[usize::from(id)].name;
            // What the kernel gives the style at a body: its size, weight and line height.
            let row = |body: f32| {
                let size = relative::text_style_size(id, body);
                let leading = match relative::text_style_leading(id, column, body) {
                    exact_kernel_style::LineHeight::Number(n) => Some(n * size),
                    _ => None,
                };
                (size, relative::text_style_weight(id, column), leading)
            };
            for (at, &first) in bodies.iter().enumerate() {
                // The last request for each text: the style it was measured at.
                let asked = Rc::new(RefCell::new(BTreeMap::new()));
                let seen = asked.clone();
                let index = relative::column_index(column);
                let mut inputs = SessionInputs::with_column(1, index).unwrap();
                inputs.driver = Some(exact_core_layout::driver_all_without_inline);
                inputs.body = BodyFont::from_points(first).unwrap();
                inputs.measure = Some(Rc::new(move |r: &TextRequest<'_>| {
                    let style = (r.size, r.weight, r.leading);
                    seen.borrow_mut().insert(r.text.to_owned(), style);
                    [r.size, r.size, r.size]
                }));
                let mut s = inputs.session();
                let named = || size(StyleValue::NamedFont(u16::from(id)));
                let root = s
                    .turn(|t| {
                        let kind = LayoutKind::Container;
                        let root = t.layout_node("", None, kind, space, StyleSite::default())?;
                        let none = Constraints::default();
                        t.layout_node("direct", Some(root), LayoutKind::Text, none, named())?;
                        let own = size(StyleValue::Length(10 * 64));
                        let held = t.layout_node("", Some(root), kind, none, own)?;
                        t.layout_node("held", Some(held), LayoutKind::Text, none, named())?;
                        Ok(root)
                    })
                    .unwrap();
                // Mounted at the first body, then resized to the next two in turn.
                for step in 0..3 {
                    let body = bodies[(at + step) % bodies.len()];
                    let font = BodyFont::from_points(body).unwrap();
                    s.resize_session(&[root], space, font).unwrap();
                    for text in ["direct", "held"] {
                        let measured = asked.borrow().get(text).copied();
                        if measured != Some(row(body)) {
                            failures.push(format!(
                                "{column:?} {name} {text} at {body} points from {first}: measured at {measured:?}, the kernel's size, weight and line height are {:?}",
                                row(body)
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of them:\n{}",
        failures.len(),
        failures[..failures.len().min(8)].join("\n")
    );
}

/// The named styles' reader is a link of the session. A session without it is one whose
/// plan names no style: a box that names one there is refused as a turn, and the same box
/// mounts where the link is held.
#[test]
fn a_named_style_without_its_link_is_refused_as_a_turn() {
    let space = Constraints::new(320 * 64, 640 * 64);
    let mount = |reader: Option<named::NamedStyles>| {
        let mut inputs = SessionInputs::from(1);
        inputs.driver = Some(exact_core_layout::driver_all_without_inline);
        let mut s = inputs.with_links(None, reader);
        let named = property(StylePropId::FONT_SIZE, StyleValue::NamedFont(0));
        let site = StyleSite::new(StyleIr::compile(&[named]).unwrap());
        let mounted = s.turn(|t| t.layout_node("", None, LayoutKind::Container, space, site));
        mounted
            .map(|_| ())
            .map_err(|verdict| format!("{verdict:?}"))
    };
    assert_eq!(mount(None), Err("Refused(Fault(InvalidPlan))".into()));
    assert_eq!(mount(Some(named::NAMED_STYLES)), Ok(()));
}

/// A body change visits each root and each box whose size starts from a named style, and
/// no other box: under a container that declares its own size, 10,000 fixed boxes and one
/// title are two restyle visits, the root's and the title's, where a tree of ten such
/// boxes is the same two. The visits are the restyle visits the cost laws read, and the
/// pages of the set of named boxes read to find the title are counted beside them: one,
/// the title's, among ten slots and among 10,000. A refused body change leaves the
/// session's named boxes as they were: the next one visits the same two, and a title
/// unmounted since is not visited and no page is read for it. A root that is itself named
/// is visited once, as a root.
#[cfg(debug_assertions)]
#[test]
fn a_body_change_visits_the_roots_and_the_named_boxes_alone() {
    let size = |value| {
        StyleSite::new(StyleIr::compile(&[property(StylePropId::FONT_SIZE, value)]).unwrap())
    };
    let space = Constraints::new(320 * 64, 640 * 64);
    let body = |points| BodyFont::from_points(points).unwrap();
    for boxes in [10, 10_000] {
        let mut inputs = SessionInputs::from(1);
        inputs.driver = Some(exact_core_layout::driver_all_without_inline);
        let mut s = inputs.session();
        let (root, title) = s
            .turn(|t| {
                let (kind, none) = (LayoutKind::Container, Constraints::default());
                let root = t.layout_node("", None, kind, space, StyleSite::default())?;
                let held = size(StyleValue::Length(10 * 64));
                let holder = t.layout_node("", Some(root), kind, none, held)?;
                let fixed = StyleSite::new(StyleIr::compile(&[
                    property(StylePropId::WIDTH, StyleValue::Length(64)),
                    property(StylePropId::HEIGHT, StyleValue::Length(64)),
                ])?);
                for _ in 0..boxes {
                    t.layout_node("", Some(holder), kind, none, fixed.clone())?;
                }
                let named = size(StyleValue::NamedFont(0));
                let title = t.layout_node("", Some(holder), kind, none, named)?;
                Ok((root, title))
            })
            .unwrap();
        let sized = |s: &CoreSession| {
            let style = s.computed_style(title).unwrap();
            style.text.size(style.font_size)
        };
        let row = |points| exact_kernel_style::style::relative::text_style_size(0, points);
        assert_eq!(sized(&s), row(16.));
        let visits = |s: &CoreSession, expected: u64, turn: &str| {
            let visits = s.layout_counters().restyle_visits;
            assert_eq!(
                visits, expected,
                "{boxes} boxes, {turn}: {visits} restyle visits"
            );
            let pages = s.layout_counters().named_reads;
            assert_eq!(
                pages,
                expected - 1,
                "{boxes} boxes, {turn}: {pages} pages of the named boxes read"
            );
        };
        s.resize_session(&[root], space, body(20.)).unwrap();
        visits(&s, 2, "the first body");
        assert_eq!(sized(&s), row(20.));
        // A refused body change is rolled back with what it marked.
        let refused = s.turn(|t| {
            t.set_body_font(&[root], body(28.))?;
            Err::<(), _>(CoreFault::BudgetExceeded)
        });
        assert!(refused.is_err());
        assert_eq!(sized(&s), row(20.));
        s.resize_session(&[root], space, body(17.)).unwrap();
        visits(&s, 2, "a body after a refused one");
        assert_eq!(sized(&s), row(17.));
        // An unmount a refused turn made is undone, and the title is visited again; one
        // that commits takes the title out of the body's dependents.
        let refused = s.turn(|t| {
            t.remove(title)?;
            Err::<(), _>(CoreFault::BudgetExceeded)
        });
        assert!(refused.is_err());
        s.resize_session(&[root], space, body(20.)).unwrap();
        visits(&s, 2, "a body after a refused unmount");
        assert_eq!(sized(&s), row(20.));
        s.turn(|t| t.remove(title)).unwrap();
        s.resize_session(&[root], space, body(16.)).unwrap();
        visits(&s, 1, "a body after the unmount");
    }
    let mut inputs = SessionInputs::from(1);
    inputs.driver = Some(exact_core_layout::driver_all_without_inline);
    let mut s = inputs.session();
    let kind = LayoutKind::Container;
    let named = size(StyleValue::NamedFont(0));
    let root = s.turn(|t| t.layout_node("", None, kind, space, named));
    s.resize_session(&[root.unwrap()], space, body(20.))
        .unwrap();
    let visits = s.layout_counters().restyle_visits;
    assert_eq!(visits, 1, "a named root: {visits} restyle visits");
}

/// The first style and body at which a reading of the named styles is not the kernel's
/// size to the bit, over every body on the 1/64-point grid to 128 points: below the
/// first row, at each row, between each two and above the last.
fn departs(read: impl Fn(u8, f32) -> f32) -> Option<(&'static str, f32)> {
    use exact_kernel_style::style::relative::text_style_size;
    let styles = exact_kernel_style::TEXT_STYLES.iter().enumerate();
    styles.into_iter().find_map(|(id, row)| {
        let unlike = |body: &f32| {
            read(id as u8, *body).to_bits() != text_style_size(id as u8, *body).to_bits()
        };
        let mut bodies = (1..=128 * 64).map(|units| units as f32 / 64.);
        bodies.find(unlike).map(|body| (row.name, body))
    })
}

/// The core reads a named style's size as the kernel does: the two are written apart
/// (`engine/core/src/style_ir/named.rs` from the rows `engine/core/build.rs` copies, and
/// `kernel/src/style/relative.rs`), and this is their comparison, which the blocking
/// gate runs on a change to either. Four seeded readings are each refused at the first
/// body that tells them apart: the row of the 16-point body whatever the body is; the
/// row above in place of the line between two; the end rows held where they scale; and
/// the line between two taken in binary64 and rounded once.
#[test]
fn a_named_size_is_the_kernels_at_every_body_on_the_grid() {
    let core = |id: u8, body: f32| {
        named::size(u16::from(id), BodyFont::from_points(body).unwrap()).unwrap()
    };
    let rows = exact_kernel_style::TEXT_STYLES;
    assert_eq!(named::size(rows.len() as u16, BodyFont::default()), None);
    assert_eq!(departs(core), None);
    let bodies = exact_kernel_style::TEXT_STYLE_BODIES;
    let last = bodies.len() - 1;
    for (id, row) in rows.iter().enumerate() {
        let at = |i: usize| core(id as u8, bodies[i]);
        let read: Vec<f32> = (0..bodies.len()).map(at).collect();
        assert_eq!((row.name, &read[..]), (row.name, row.sizes));
    }
    let sixteen = |id, _| core(id, 16.);
    assert_eq!(departs(sixteen), Some(("large-title", 1. / 64.)));
    let above = |id: u8, body: f32| match bodies.iter().position(|&b| b >= body) {
        Some(i) if i > 0 => rows[usize::from(id)].sizes[i],
        _ => core(id, body),
    };
    assert_eq!(departs(above), Some(("large-title", 13. + 1. / 64.)));
    let held = |id, body: f32| core(id, body.clamp(bodies[0], bodies[last]));
    assert_eq!(departs(held), Some(("large-title", 1. / 64.)));
    let wide = |id: u8, body: f32| {
        let Some(i) = bodies.iter().position(|&b| b >= body).filter(|&i| i > 0) else {
            return core(id, body);
        };
        let sizes = rows[usize::from(id)].sizes;
        let [b0, b1, s0, s1] = [bodies[i - 1], bodies[i], sizes[i - 1], sizes[i]].map(f64::from);
        (s0 + (s1 - s0) * ((f64::from(body) - b0) / (b1 - b0))) as f32
    };
    assert!(departs(wide).is_some());
}

/// UIKit adds its preferred style's line pitch for each further line of a label.
/// The pitch tracks Dynamic Type, including a body between two categories.
#[test]
fn uikit_pitch_tracks_the_body_and_respects_authored_leading() {
    use exact_kernel_style::style::{metrics::Column, relative};
    let body = relative::text_style("-exact-body").unwrap();
    let mut inputs = SessionInputs::with_column(1, relative::column_index(Column::Ios)).unwrap();
    inputs.driver = Some(exact_core_layout::driver_all_without_inline);
    let mut session = inputs.session();
    let space = Constraints::new(320 * 64, 640 * 64);
    let site = |leading| {
        let mut rules = vec![property(
            StylePropId::FONT_SIZE,
            StyleValue::NamedFont(body.into()),
        )];
        if let Some(value) = leading {
            rules.push(property(StylePropId::LINE_HEIGHT, value));
        }
        StyleSite::new(StyleIr::compile(&rules).unwrap())
    };
    let (root, named, authored, natural) = session
        .turn(|turn| {
            let root =
                turn.layout_node("", None, LayoutKind::Container, space, StyleSite::default())?;
            let mut label = |value| {
                turn.layout_node(
                    "Ag",
                    Some(root),
                    LayoutKind::Text,
                    Constraints::default(),
                    site(value),
                )
            };
            Ok((
                root,
                label(None)?,
                label(Some(StyleValue::Length(31 * 64)))?,
                label(Some(StyleValue::Auto))?,
            ))
        })
        .unwrap();
    for (size, pitch) in [
        (14., 19.),
        (17., 22.),
        (18., 23.),
        (23., 29.),
        (28., 34.),
        (53., 62.),
    ] {
        session
            .resize_session(&[root], space, BodyFont::from_points(size).unwrap())
            .unwrap();
        let height = |node| {
            let style = session.computed_style(node).unwrap();
            style
                .text
                .start
                .line_height(style.text.size(style.font_size))
        };
        assert!(
            (height(named).unwrap_or(0.) - pitch).abs() < 0.00001,
            "body {size} expected {pitch}, got {:?}",
            height(named)
        );
        assert_eq!(height(authored), Some(31.));
        assert_eq!(height(natural), None);
    }
}

#[test]
fn flex_direction_preserves_existing_tags_and_rejects_unknown_directions() {
    use FlexDirection::*;
    for (tag, direction) in [(0, Row), (1, Column), (2, RowReverse), (3, ColumnReverse)] {
        let declaration = property(
            StylePropId::FLEX_DIRECTION,
            StyleValue::FlexDirection(direction),
        );
        let style = StyleIr::compile(&[declaration]).unwrap();
        let mut bytes = style.encode().unwrap();
        assert!(bytes.ends_with(&[6, tag]));
        assert_eq!(StyleIr::decode(&bytes).unwrap(), style);
        *bytes.last_mut().unwrap() = 4;
        assert_eq!(StyleIr::decode(&bytes), Err(CoreFault::MalformedStyle));
    }
}
