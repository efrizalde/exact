//! The kept job against a fresh layout and the browser's recording, at shapes the
//! generated laws do not reach. Each test names one behaviour and fails on a driver
//! without it.
#![forbid(unsafe_code)]
use exact_core::{
    layout_seam::{
        Constraints, Grid, GridMeasure, LayoutDelta, LayoutDriver, LayoutFlush, LayoutKind,
        LayoutRefusalKey, MeasureFont, Measurement, Rect, TextSource,
    },
    style_ir::*,
    CoreFault, CoreSession, CoreVerdict, RefusalCause, SlotId,
};
use exact_core_layout::driver_all_without_inline;
use std::{cell::RefCell, rc::Rc};

fn site(rules: &[(StylePropId, StyleValue)]) -> StyleSite {
    let rules: Vec<_> = rules
        .iter()
        .map(|&(property, value)| StyleRule {
            selector: Selector::default(),
            specificity: 1,
            order: 0,
            property,
            operand: StyleOperand::Value(value),
        })
        .collect();
    StyleSite::new(StyleIr::compile(&rules).unwrap())
}

fn px(units: i32) -> StyleValue {
    StyleValue::Length(units * 64)
}

fn session() -> CoreSession {
    let mut s = CoreSession::new(1);
    s.set_layout_factory(Some(driver_all_without_inline));
    s
}

fn rect(s: &CoreSession, id: SlotId) -> Rect {
    s.reader().get(id).unwrap().layout.unwrap().rect
}

fn in_px(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x: x * 64,
        y: y * 64,
        width: width * 64,
        height: height * 64,
    }
}

const NONE: Constraints = Constraints {
    width: 0,
    height: 0,
};

#[test]
fn a_native_overlay_fills_its_opposing_insets() {
    let mut s = session();
    let space = Constraints::new(300 * 64, 200 * 64);
    let frame = site(&[
        (StylePropId::POSITION, StyleValue::Keyword(1)),
        (StylePropId::WIDTH, px(300)),
        (StylePropId::HEIGHT, px(200)),
    ]);
    let overlay = site(&[
        (StylePropId::POSITION, StyleValue::Keyword(2)),
        (StylePropId::TOP, px(10)),
        (StylePropId::RIGHT, px(20)),
        (StylePropId::BOTTOM, px(30)),
        (StylePropId::LEFT, px(40)),
    ]);
    let native = s
        .turn(|t| {
            let root = t.layout_node("", None, LayoutKind::Container, space, frame)?;
            t.layout_node("", Some(root), LayoutKind::NativeView, NONE, overlay)
        })
        .unwrap();
    assert_eq!(rect(&s, native), in_px(40, 10, 240, 160));
}

/// The browser's recording `position/abs_left_top` puts a sole absolutely positioned
/// box of 30 by 40 with `left: 10` and `top: 20` at its insets in the viewport.
#[test]
fn a_sole_positioned_root_is_placed_at_its_insets() {
    let mut s = session();
    let style = site(&[
        (StylePropId::POSITION, StyleValue::Keyword(2)),
        (StylePropId::LEFT, px(10)),
        (StylePropId::TOP, px(20)),
        (StylePropId::WIDTH, px(30)),
        (StylePropId::HEIGHT, px(40)),
    ]);
    let space = Constraints::new(800 * 64, 600 * 64);
    let root = s
        .turn(|t| t.layout_node("", None, LayoutKind::Container, space, style))
        .unwrap();
    assert_eq!(rect(&s, root), in_px(10, 20, 30, 40));
}

/// A root 30 wide in a viewport 800 wide stays at the viewport's left edge whether it
/// is mounted right-to-left or restyled so: the pinned browser records it there
/// (`position/579/direction:rtl;width:30px;height:40px`), a box's own direction not
/// placing it.
#[test]
fn a_roots_own_direction_does_not_move_it() {
    let narrow = |direction| {
        site(&[
            (StylePropId::WIDTH, px(30)),
            (StylePropId::HEIGHT, px(10)),
            (StylePropId::DIRECTION, StyleValue::Direction(direction)),
        ])
    };
    let space = Constraints::new(800 * 64, 600 * 64);
    let mut kept = session();
    let root = kept
        .turn(|t| {
            t.layout_node(
                "",
                None,
                LayoutKind::Container,
                space,
                narrow(Direction::Ltr),
            )
        })
        .unwrap();
    assert_eq!(rect(&kept, root), in_px(0, 0, 30, 10));
    kept.turn(|t| t.set_layout_style(root, narrow(Direction::Rtl)))
        .unwrap();
    let mut fresh = session();
    let fresh_root = fresh
        .turn(|t| {
            t.layout_node(
                "",
                None,
                LayoutKind::Container,
                space,
                narrow(Direction::Rtl),
            )
        })
        .unwrap();
    assert_eq!(rect(&fresh, fresh_root), in_px(0, 0, 30, 10));
    assert_eq!(rect(&kept, root), rect(&fresh, fresh_root));
}

/// An automatic-width button box holding a 30-wide box, under a flex container 400
/// wide: when only the container's display changes to block, the button takes its
/// contents' width, as a button mounted under a block does.
#[test]
fn a_button_box_follows_its_parents_display() {
    let container = |display| {
        site(&[
            (StylePropId::DISPLAY, StyleValue::Display(display)),
            (StylePropId::WIDTH, px(400)),
        ])
    };
    let build = |s: &mut CoreSession, display| {
        s.turn(|t| {
            let space = Constraints::new(800 * 64, 600 * 64);
            let parent =
                t.layout_node("", None, LayoutKind::Container, space, container(display))?;
            let none = StyleSite::default();
            let button = t.layout_node("", Some(parent), LayoutKind::ButtonBox, NONE, none)?;
            let inner = site(&[(StylePropId::WIDTH, px(30)), (StylePropId::HEIGHT, px(10))]);
            t.layout_node("", Some(button), LayoutKind::Container, NONE, inner)?;
            Ok((parent, button))
        })
        .unwrap()
    };
    let mut kept = session();
    let (parent, button) = build(&mut kept, Display::Flex);
    kept.turn(|t| t.set_layout_style(parent, container(Display::Block)))
        .unwrap();
    let mut fresh = session();
    let (_, fresh_button) = build(&mut fresh, Display::Block);
    assert_eq!(rect(&fresh, fresh_button).width, 30 * 64);
    assert_eq!(rect(&kept, button), rect(&fresh, fresh_button));
}

#[test]
fn a_sized_button_caption_reflows_its_glyphs_in_a_flex_row() {
    let mut s = CoreSession::new(1);
    let shaper = Rc::new(RefCell::new(exact_layout::DeterministicShaper::default()));
    s.set_layout_driver(Some(exact_core_layout::driver_all_with_inline(shaper)));
    let caption_style = |width| {
        site(&[
            (StylePropId::WIDTH, px(width)),
            (StylePropId::HEIGHT, px(100)),
        ])
    };
    let label = "Meal plan for Friday";
    let (button, caption) = s
        .turn(|t| {
            let row = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(320 * 64, 130 * 64),
                site(&[
                    (StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
                    (
                        StylePropId::FLEX_DIRECTION,
                        StyleValue::FlexDirection(FlexDirection::Row),
                    ),
                ]),
            )?;
            let button = t.layout_node(
                "",
                Some(row),
                LayoutKind::ButtonBox,
                NONE,
                site(&[
                    (StylePropId::WIDTH, px(160)),
                    (StylePropId::HEIGHT, px(130)),
                ]),
            )?;
            let caption = t.layout_node(
                label,
                Some(button),
                LayoutKind::Text,
                NONE,
                caption_style(150),
            )?;
            Ok((button, caption))
        })
        .unwrap();
    let lines = |s: &CoreSession| {
        let doc = exact_scene::exgl::decode_base64(&s.glyph_lines(caption).unwrap()).unwrap();
        assert_eq!(doc.source_text, label);
        doc.lines.len()
    };
    let frame = rect(&s, button);
    assert_eq!((frame.width, frame.height), (160 * 64, 130 * 64));
    let before = lines(&s);
    s.turn(|t| t.set_layout_style(caption, caption_style(100)))
        .unwrap();
    let resized = rect(&s, caption);
    assert_eq!((resized.width, resized.height), (100 * 64, 100 * 64));
    assert_eq!(rect(&s, button), frame);
    assert!(lines(&s) > before);
}

/// A host whose first line sits at 8 for a text beginning with `b` and at 12
/// otherwise, in a box of one size.
struct Host;
impl GridMeasure for Host {
    fn measure(
        &self,
        text: &str,
        font: MeasureFont<'_>,
        width: i32,
    ) -> Result<Measurement, CoreFault> {
        let font = font.size.units;
        Ok(Measurement {
            width: (font / 2).min(width),
            height: font,
            baseline: if text.starts_with('b') {
                font / 2
            } else {
                font - font / 4
            },
        })
    }
}

/// A driver double that keeps every frame the driver emits.
struct Recorder {
    inner: Box<dyn LayoutDriver>,
    frames: Rc<RefCell<Vec<LayoutDelta>>>,
}
impl LayoutDriver for Recorder {
    fn set_root_font(
        &mut self,
        body: exact_core::style_ir::BodyFont,
    ) -> Result<bool, exact_core::CoreFault> {
        self.inner.set_root_font(body)
    }
    fn set_text_source(&mut self, source: &TextSource) {
        self.inner.set_text_source(source);
    }

    fn retire(self: Box<Self>) -> exact_core::layout_seam::LayoutRetirement {
        self.inner.retire()
    }

    fn begin(&mut self) {
        self.inner.begin()
    }
    fn commit(&mut self) -> bool {
        self.inner.commit()
    }
    fn rollback(&mut self) -> Option<u64> {
        self.inner.rollback()
    }
    fn mount(
        &mut self,
        id: SlotId,
        parent: Option<SlotId>,
        kind: LayoutKind,
        style: &ComputedStyle,
        text: &str,
        root_space: Option<Constraints>,
    ) -> Result<bool, CoreFault> {
        self.inner.mount(id, parent, kind, style, text, root_space)
    }
    fn unmount(&mut self, id: SlotId) -> Result<bool, CoreFault> {
        self.inner.unmount(id)
    }
    fn place_before(
        &mut self,
        id: SlotId,
        parent: SlotId,
        before: Option<SlotId>,
    ) -> Result<(), CoreFault> {
        self.inner.place_before(id, parent, before)
    }
    fn set_style(&mut self, id: SlotId, style: &ComputedStyle) -> Result<(), CoreFault> {
        self.inner.set_style(id, style)
    }
    fn set_text(&mut self, id: SlotId, text: &str) -> Result<bool, CoreFault> {
        self.inner.set_text(id, text)
    }
    fn set_kind(&mut self, id: SlotId, kind: LayoutKind) -> Result<(), CoreFault> {
        self.inner.set_kind(id, kind)
    }
    fn constrain_root(&mut self, id: SlotId, space: Constraints) -> Result<(), CoreFault> {
        self.inner.constrain_root(id, space)
    }
    fn flush<'a>(
        &'a mut self,
        text: &'a TextSource,
        emit: &'a mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> LayoutFlush<'a> {
        Box::pin(async move {
            let frames = self.frames.clone();
            self.inner
                .flush(text, &mut |delta| {
                    frames.borrow_mut().push(delta);
                    emit(delta)
                })
                .await
        })
    }
}

/// A text box 5 high holds both baselines at 5. The first line still moves from 12 to
/// 8 when the text changes, and the driver publishes the box again with it.
#[test]
fn a_first_line_that_moves_inside_a_held_baseline_is_published() {
    let frames = Rc::new(RefCell::new(Vec::new()));
    let mut s = CoreSession::with_text_measurer(1, Box::new(Grid(Host)));
    s.set_layout_driver(Some(Box::new(Recorder {
        inner: driver_all_without_inline(),
        frames: frames.clone(),
    })));
    let space = Constraints::new(200 * 64, 200 * 64);
    let short = site(&[(StylePropId::HEIGHT, px(5))]);
    let id = s
        .turn(|t| {
            let root =
                t.layout_node("", None, LayoutKind::Container, space, StyleSite::default())?;
            t.layout_node("a", Some(root), LayoutKind::Text, NONE, short)
        })
        .unwrap();
    let last = |frames: &Rc<RefCell<Vec<LayoutDelta>>>| {
        let frames = frames.borrow();
        frames.iter().rfind(|d| d.id == id).copied()
    };
    let first = last(&frames).expect("the text box is published");
    assert_eq!((first.baseline, first.first_line), (5 * 64, 12 * 64));
    frames.borrow_mut().clear();
    s.turn(|t| t.set_text(id, "b")).unwrap();
    let second = last(&frames).expect("the text box is published again");
    assert_eq!((second.baseline, second.first_line), (5 * 64, 8 * 64));
    assert_eq!(second.rect, first.rect);
}

/// With typography on, the session publishes that first line: the kept session's
/// output is the fresh one's.
#[cfg(exact_typography)]
#[test]
fn the_session_publishes_a_moved_first_line() {
    let build = |text: &str| {
        let mut s = CoreSession::with_text_measurer(1, Box::new(Grid(Host)));
        s.set_layout_factory(Some(driver_all_without_inline));
        let space = Constraints::new(200 * 64, 200 * 64);
        let short = site(&[(StylePropId::HEIGHT, px(5))]);
        let id = s
            .turn(|t| {
                let root =
                    t.layout_node("", None, LayoutKind::Container, space, StyleSite::default())?;
                t.layout_node(text, Some(root), LayoutKind::Text, NONE, short)
            })
            .unwrap();
        (s, id)
    };
    let (mut kept, id) = build("a");
    kept.turn(|t| t.set_text(id, "b")).unwrap();
    let (fresh, fresh_id) = build("b");
    let output = |s: &CoreSession, id| {
        let mut layout = s.reader().get(id).unwrap().layout.unwrap();
        layout.parent = None;
        format!("{layout:?}")
    };
    assert_eq!(output(&kept, id), output(&fresh, fresh_id));
}

fn refused(verdict: Result<SlotId, CoreVerdict>) -> Option<&'static str> {
    match verdict {
        Err(CoreVerdict::Refused(RefusalCause::Fault(CoreFault::LayoutRefused(key)))) => {
            Some(key.key())
        }
        _ => None,
    }
}

/// An absolutely positioned box with `align-self: end` and automatic insets, in a
/// positioned block: the block solver has no positioned alignment and says so. The
/// box is not published at its static position as if the property were absent.
#[test]
fn a_positioned_boxs_own_alignment_reaches_the_solver_and_is_refused_by_name() {
    let mut s = session();
    let verdict = s.turn(|t| {
        let space = Constraints::new(800 * 64, 600 * 64);
        let parent = site(&[
            (StylePropId::POSITION, StyleValue::Keyword(1)),
            (StylePropId::WIDTH, px(400)),
            (StylePropId::HEIGHT, px(200)),
        ]);
        let parent = t.layout_node("", None, LayoutKind::Container, space, parent)?;
        let child = site(&[
            (StylePropId::POSITION, StyleValue::Keyword(2)),
            (StylePropId::WIDTH, px(30)),
            (StylePropId::HEIGHT, px(40)),
            (StylePropId::ALIGN_SELF, StyleValue::Keyword(3)),
        ]);
        let child = t.layout_node("", Some(parent), LayoutKind::Container, NONE, child)?;
        t.into_view(|q| q.layout(child).map(|_| child))
    });
    assert_eq!(refused(verdict), Some("layout.positioned-block-alignment"));
    assert_eq!(
        LayoutRefusalKey::PositionedBlockAlignment.key(),
        "layout.positioned-block-alignment"
    );
}

/// A bare grid of 4,097 children needs 4,097 implicit rows: the grid solver's limit
/// of 4,096 tracks reaches the session as that refusal.
#[test]
fn a_grid_past_its_track_limit_is_refused_by_name() {
    let mut s = session();
    let verdict = s.turn(|t| {
        let space = Constraints::new(800 * 64, 600 * 64);
        let grid = site(&[(StylePropId::DISPLAY, StyleValue::Display(Display::Grid))]);
        let grid = t.layout_node("", None, LayoutKind::Container, space, grid)?;
        for _ in 0..4097 {
            let cell = site(&[(StylePropId::HEIGHT, px(1))]);
            t.layout_node("", Some(grid), LayoutKind::Container, NONE, cell)?;
        }
        t.into_view(|q| q.layout(grid).map(|_| grid))
    });
    assert_eq!(refused(verdict), Some("layout.grid-track-limit"));
    // Admission counts against the limit the solver holds.
    assert_eq!(
        exact_core::layout_seam::GRID_TRACK_LIMIT,
        exact_layout_grid::MAX_GRID_TRACKS
    );
}

/// A grid that declares a column template on a driver with no template resolver is
/// refused as malformed, not laid out with no declared columns.
#[test]
fn a_grid_template_without_a_resolver_is_refused() {
    let grid = |columns: Option<u32>| {
        let mut s = session();
        s.turn(|t| {
            let space = Constraints::new(800 * 64, 600 * 64);
            let mut rules = vec![(StylePropId::DISPLAY, StyleValue::Display(Display::Grid))];
            rules
                .extend(columns.map(|id| (StylePropId::GRID_COLUMNS, StyleValue::GridColumns(id))));
            let grid = t.layout_node("", None, LayoutKind::Container, space, site(&rules))?;
            let cell = site(&[(StylePropId::HEIGHT, px(1))]);
            t.layout_node("", Some(grid), LayoutKind::Container, NONE, cell)?;
            t.into_view(|q| q.layout(grid).map(|_| grid))
        })
    };
    assert!(grid(None).is_ok());
    assert!(
        matches!(
            grid(Some(1)),
            Err(CoreVerdict::Refused(RefusalCause::Fault(
                CoreFault::MalformedStyle
            )))
        ),
        "{:?}",
        grid(Some(1)).map(|_| ())
    );
}

/// A field's sample is measured at the width it is offered: with the monospace grid and
/// a 16 px font the 20-character sample takes four lines at 40 px and one at 160 px, so
/// a field restyled from 40 px wide to 160 is 16 px high, as a fresh session lays it
/// out.
#[test]
fn a_field_is_measured_again_at_a_new_width() {
    let wide = |width: i32| site(&[(StylePropId::WIDTH, px(width))]);
    let mount = |s: &mut CoreSession, width: i32| {
        let space = Constraints::new(800 * 64, 600 * 64);
        s.turn(|t| {
            let p = t.layout_node("", None, LayoutKind::Container, space, site(&[]))?;
            t.layout_node("", Some(p), LayoutKind::Field, NONE, wide(width))
        })
        .unwrap()
    };
    let mut kept = session();
    let f = mount(&mut kept, 40);
    assert_eq!(rect(&kept, f), in_px(0, 0, 40, 64));
    kept.turn(|t| t.set_layout_style(f, wide(160))).unwrap();
    let mut fresh = session();
    let g = mount(&mut fresh, 160);
    assert_eq!(
        (rect(&kept, f), rect(&fresh, g)),
        (in_px(0, 0, 160, 16), in_px(0, 0, 160, 16))
    );
}

/// A root button box of automatic width holding a 30-wide box, in a viewport 400 wide,
/// takes its contents' width as it does under a 400-wide block: its solver places it in
/// its viewport, a block. So too when it is restyled, and when its parent is removed
/// and it becomes a root.
#[test]
fn a_root_button_box_reads_its_viewport_as_its_parent() {
    let space = Constraints::new(400 * 64, 600 * 64);
    let inner = || site(&[(StylePropId::WIDTH, px(30)), (StylePropId::HEIGHT, px(10))]);
    let mut s = session();
    let (button, other) = s
        .turn(|t| {
            let none = StyleSite::default();
            let button = t.layout_node("", None, LayoutKind::ButtonBox, space, none.clone())?;
            t.layout_node("", Some(button), LayoutKind::Container, NONE, inner())?;
            let flex = site(&[(StylePropId::DISPLAY, StyleValue::Display(Display::Flex))]);
            let holder = t.layout_node("", None, LayoutKind::Container, space, flex)?;
            let other = t.layout_node("", Some(holder), LayoutKind::ButtonBox, NONE, none)?;
            t.layout_node("", Some(other), LayoutKind::Container, NONE, inner())?;
            t.remove(holder)?;
            t.constrain_root(other, space)?;
            Ok((button, other))
        })
        .unwrap();
    assert_eq!(rect(&s, button).width, 30 * 64);
    assert_eq!(rect(&s, other).width, 30 * 64);
    let padded = site(&[(StylePropId::PADDING, px(1))]);
    s.turn(|t| t.set_layout_style(button, padded)).unwrap();
    assert_eq!(rect(&s, button).width, 32 * 64);
}

/// A native button's caption is no box of the solvers; when only the button is removed
/// the core makes the caption a root, and the driver lays it out as one: a 30 by 10
/// text, as a fresh root of the same text is. A caption holding a caption brings it
/// along as its child.
#[test]
fn a_caption_left_by_its_removed_button_is_laid_out_as_a_root() {
    let sized = || site(&[(StylePropId::WIDTH, px(30)), (StylePropId::HEIGHT, px(10))]);
    let space = Constraints::new(400 * 64, 600 * 64);
    let mut s = session();
    let (button, caption, nested) = s
        .turn(|t| {
            let none = StyleSite::default();
            let button = t.layout_node("", None, LayoutKind::Button, space, none.clone())?;
            let caption = t.layout_node("ok", Some(button), LayoutKind::Text, NONE, sized())?;
            let holder = t.layout_node("", Some(button), LayoutKind::Container, NONE, none)?;
            let nested = t.layout_node("ok", Some(holder), LayoutKind::Text, NONE, sized())?;
            Ok((button, caption, nested))
        })
        .unwrap();
    s.turn(|t| t.remove(button)).unwrap();
    let mut fresh = session();
    let alone = fresh
        .turn(|t| t.layout_node("ok", None, LayoutKind::Text, NONE, sized()))
        .unwrap();
    assert_eq!(rect(&fresh, alone), in_px(0, 0, 30, 10));
    assert_eq!(rect(&s, caption), rect(&fresh, alone));
    assert_eq!(rect(&s, nested), in_px(0, 0, 30, 10));
}

/// Single-chain Tier-2 boot (`LLP 1236.000` D1): a Tier-2 Contract plan combining
/// `grid-template-columns`, `calc(12px + env(safe-area-inset-bottom))`, dynamic
/// `min(100px, 50vw)`, bound `text-wrap=(bal ? "balance" : "auto")`, `<time>`
/// reservation, and Arabic RTL text boots and lays out cleanly through the ONE
/// `driver -> attach_shaper -> grid -> math -> typography` pipeline.
#[cfg(exact_tier2_text)]
#[test]
fn single_chain_tier2_boot_grid_math_env_bound_wrap_time_and_rtl() {
    use exact_core::layout_seam::SessionInputs;
    use exact_core_plan::{Admitted, StyleColumn};
    use exact_layout::{DeterministicShaper, Shaper};
    use exact_plan::ActionsId;

    let src = r#"
component App
  state bal = true
  state eventAt = 1796774400000
  action toggle
    bal = !bal
  view
    view display="grid" grid-template-columns="120px 1fr" padding-bottom="calc(12px + env(safe-area-inset-bottom))" width="100%"
      view width="min(100px, 50vw)" height=40 testId="math-box"
      view testId="col-right"
        text "Balanced headlines avoid an awkward short orphan word across widths." text-wrap=(bal ? "balance" : "auto") testId="bound-wrap"
        text "يدعم المحرك تشكيل النصوص العربية من اليمين إلى اليسار" direction="rtl" testId="rtl-text"
        time datetime=eventAt format="relative" testId="live-time"
"#;
    let plan = exact_plan::Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    assert!(exact_core_plan::needs_tier2_text(&plan));

    let links = exact_core_link::dynamic(StyleColumn::Web);
    let admitted = Admitted::<true, { u32::MAX }>::new(plan, links).unwrap();
    let shaper: Rc<RefCell<dyn Shaper>> = Rc::new(RefCell::new(DeterministicShaper::default()));

    // Dynamic host supplies driver_all_with_inline via driver_instance and STILL receives
    // grid.configure + math + typography in the single pipeline.
    let mut inputs = SessionInputs::with_column(1, 0).unwrap();
    inputs.insets = [0, 0, 20 * 64, 0]; // bottom safe-area inset = 20px
    inputs.driver_instance = Some(exact_core_layout::driver_all_with_inline(shaper.clone()));
    let mut session = admitted
        .boot(inputs, Constraints::new(360 * 64, 600 * 64), "/", 0.0)
        .unwrap();

    // 1. Grid columns installed (`grid.configure` ran!): second column starts at x == 120px.
    let right_id = session.target("col-right").expect("col-right");
    let right_rect = session.core().layout_output(right_id).unwrap().rect;
    assert_eq!(
        right_rect.x,
        120 * 64,
        "grid-template-columns must place col-right at 120px"
    );
    assert_eq!(
        right_rect.width,
        240 * 64,
        "1fr second track must span 360 - 120 = 240px"
    );

    // 2. Dynamic math + env(safe-area-inset-bottom) resolved (`math` decorator ran!).
    let math_id = session.target("math-box").expect("math-box");
    assert_eq!(
        session.core().layout_output(math_id).unwrap().rect.width,
        100 * 64,
        "min(100px, 50vw) at 360px viewport must resolve to 100px"
    );
    let root_id = session.reader().node_at(0).unwrap().id;
    let root_h = session.core().layout_output(root_id).unwrap().rect.height;
    let content_bottom = right_rect.y + right_rect.height;
    assert!(
        root_h >= content_bottom + 32 * 64,
        "padding-bottom calc(12px + 20px inset) must add 32px: root_h={} content_bottom={}",
        root_h / 64,
        content_bottom / 64
    );

    // 3. Bound `text-wrap=(bal ? "balance" : "auto")` toggles cleanly and produces EXGL glyph lines.
    let wrap_id = session.target("bound-wrap").expect("bound-wrap");
    assert_eq!(
        session
            .core()
            .computed_style(wrap_id)
            .unwrap()
            .typography()
            .text_wrap_style,
        1
    );
    assert!(
        session.core().glyph_lines(wrap_id).is_some(),
        "Tier-2 bound-wrap text must emit EXGL glyph lines"
    );
    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(
        session
            .core()
            .computed_style(wrap_id)
            .unwrap()
            .typography()
            .text_wrap_style,
        0
    );
    assert!(session.core().glyph_lines(wrap_id).is_some());

    // 4. Arabic RTL + live `<time>` reservation both emit Tier-2 EXGL glyph lines cleanly.
    let rtl_id = session.target("rtl-text").expect("rtl-text");
    assert!(session.core().glyph_lines(rtl_id).is_some());
    let time_id = session.target("live-time").expect("live-time");
    assert!(
        session.core().glyph_lines(time_id).is_some(),
        "<time> with reservation must stay on Tier-2 inline pipeline"
    );

    // 5. Same plan booted via `shaper_attach` on a `driver_grid_tier2` factory (as generated
    // Tier-2 products do) produces identical grid + RTL + glyph-lines layout!
    let mut prod_links = links;
    prod_links.layout = Some(exact_core_layout::driver_grid_tier2);
    let prod_admitted = Admitted::<true, { u32::MAX }>::new(admitted.plan(), prod_links).unwrap();
    let mut prod_inputs = SessionInputs::with_column(2, 0).unwrap();
    prod_inputs.insets = [0, 0, 20 * 64, 0];
    prod_inputs.shaper_attach = Some(Box::new(move |d| {
        exact_core_layout::attach_shaper(d, shaper)
    }));
    let prod_session = prod_admitted
        .boot(prod_inputs, Constraints::new(360 * 64, 600 * 64), "/", 0.0)
        .unwrap();
    let prod_right = prod_session.target("col-right").unwrap();
    assert_eq!(
        prod_session.core().layout_output(prod_right).unwrap().rect,
        right_rect
    );
    let prod_rtl = prod_session.target("rtl-text").unwrap();
    assert!(prod_session.core().glyph_lines(prod_rtl).is_some());
}

#[test]
fn sticky_position_preserves_sticky_style_insets_and_constraints_without_relative_shift() {
    use exact_layout::LayoutTree as _;

    let mut driver = exact_core_layout::inspectable_driver();
    let root = SlotId {
        slot: 0,
        generation: 1,
    };
    let scroll = SlotId {
        slot: 1,
        generation: 1,
    };
    let section = SlotId {
        slot: 2,
        generation: 1,
    };
    let sticky = SlotId {
        slot: 3,
        generation: 1,
    };
    let body = SlotId {
        slot: 4,
        generation: 1,
    };

    let mut root_style = ComputedStyle::default();
    root_style.width = px(200);
    root_style.height = px(200);

    let mut scroll_style = ComputedStyle::default();
    scroll_style.width = px(200);
    scroll_style.height = px(100);
    scroll_style.overflow[1] = 2; // Overflow::Scroll

    let mut section_style = ComputedStyle::default();
    section_style.height = px(300);

    let mut sticky_style = ComputedStyle::default();
    sticky_style.position = 3; // position: sticky
    sticky_style.insets[0] = px(12); // top: 12px
    sticky_style.height = px(32);

    let mut body_style = ComputedStyle::default();
    body_style.height = px(200);

    driver.begin();
    assert!(driver
        .mount(
            root,
            None,
            LayoutKind::Container,
            &root_style,
            "",
            Some(Constraints::new(200 * 64, 200 * 64)),
        )
        .unwrap());
    assert!(driver
        .mount(
            scroll,
            Some(root),
            LayoutKind::Scroll,
            &scroll_style,
            "",
            None,
        )
        .unwrap());
    assert!(driver
        .mount(
            section,
            Some(scroll),
            LayoutKind::Container,
            &section_style,
            "",
            None,
        )
        .unwrap());
    assert!(driver
        .mount(
            sticky,
            Some(section),
            LayoutKind::Container,
            &sticky_style,
            "",
            None,
        )
        .unwrap());
    assert!(driver
        .mount(
            body,
            Some(section),
            LayoutKind::Container,
            &body_style,
            "",
            None,
        )
        .unwrap());
    let mut deltas = Vec::new();
    let text = TextSource::default();
    driver
        .flush_sync(&text, &mut |d| {
            deltas.push(d);
            Ok(())
        })
        .unwrap();
    while !driver.commit() {}

    // At scroll 0, `position: sticky; top: 12px` keeps its normal-flow origin (not shifted by
    // `position: relative` top: 12px).
    let sticky_rect = deltas
        .iter()
        .rfind(|d| d.id == sticky)
        .expect("sticky delta")
        .rect;
    assert_eq!(sticky_rect, in_px(0, 0, 200, 32));

    // Its solver style keeps `Position::Sticky` and its authored `top: 12px` inset so
    // `LayoutJob::sticky_constraints` projects the real constraint and scroll offset.
    let (job, key) = driver.solver_box(sticky).expect("sticky solver box");
    let solved_style = job.tree().style(key);
    assert_eq!(solved_style.position, exact_layout::Position::Sticky);
    assert_eq!(
        solved_style.inset,
        [
            exact_layout::LengthValue::Px(12.),
            exact_layout::LengthValue::Auto,
            exact_layout::LengthValue::Auto,
            exact_layout::LengthValue::Auto,
        ]
    );

    let constraints = job
        .sticky_constraints(
            exact_layout::LayoutSize {
                width: exact_layout::LayoutUnit::from_raw(200 * 64),
                height: exact_layout::LayoutUnit::from_raw(200 * 64),
            },
            exact_layout::LayoutPoint::default(),
        )
        .unwrap();
    let c = constraints
        .get(&key)
        .expect("sticky constraint must be projected for sticky box");
    assert_eq!(
        c.insets[0],
        Some(exact_layout::LayoutUnit::from_raw(12 * 64))
    );
    // Scrolling down 50px pins the sticky header to `scroll.y + top = 62px`.
    let offset = c.offset(exact_layout::LayoutPoint {
        x: exact_layout::LayoutUnit::ZERO,
        y: exact_layout::LayoutUnit::from_raw(50 * 64),
    });
    assert_eq!(offset.y, exact_layout::LayoutUnit::from_raw(62 * 64));

    // A sticky box inside a flex container and a grid container also preserves normal-flow
    // layout without applying a `position: relative` offset, while projecting sticky constraints.
    for (display, extra_rule) in [
        (Display::Flex, Some(FlexDirection::Column)),
        (Display::Grid, None),
    ] {
        let mut d = exact_core_layout::inspectable_driver();
        let mut container_style = ComputedStyle::default();
        container_style.display = display;
        if let Some(dir) = extra_rule {
            container_style.flex_direction = dir;
        }
        container_style.height = px(300);

        d.begin();
        assert!(d
            .mount(
                root,
                None,
                LayoutKind::Container,
                &root_style,
                "",
                Some(Constraints::new(200 * 64, 200 * 64)),
            )
            .unwrap());
        assert!(d
            .mount(
                scroll,
                Some(root),
                LayoutKind::Scroll,
                &scroll_style,
                "",
                None
            )
            .unwrap());
        assert!(d
            .mount(
                section,
                Some(scroll),
                LayoutKind::Container,
                &container_style,
                "",
                None,
            )
            .unwrap());
        assert!(d
            .mount(
                sticky,
                Some(section),
                LayoutKind::Container,
                &sticky_style,
                "",
                None,
            )
            .unwrap());
        assert!(d
            .mount(
                body,
                Some(section),
                LayoutKind::Container,
                &body_style,
                "",
                None,
            )
            .unwrap());
        let mut out = Vec::new();
        d.flush_sync(&text, &mut |delta| {
            out.push(delta);
            Ok(())
        })
        .unwrap();
        while !d.commit() {}
        let r = out.iter().rfind(|delta| delta.id == sticky).unwrap().rect;
        assert_eq!(r, in_px(0, 0, 200, 32), "display {display:?}");
        let (job, key) = d.solver_box(sticky).unwrap();
        assert_eq!(
            job.tree().style(key).position,
            exact_layout::Position::Sticky
        );
        let sc = job
            .sticky_constraints(
                exact_layout::LayoutSize {
                    width: exact_layout::LayoutUnit::from_raw(200 * 64),
                    height: exact_layout::LayoutUnit::from_raw(200 * 64),
                },
                exact_layout::LayoutPoint::default(),
            )
            .unwrap();
        assert_eq!(
            sc[&key].insets[0],
            Some(exact_layout::LayoutUnit::from_raw(12 * 64))
        );
    }

    // A sticky box holding an absolutely positioned child still acts as its containing block.
    let mut d = exact_core_layout::inspectable_driver();
    let abs = SlotId {
        slot: 5,
        generation: 1,
    };
    let mut abs_style = ComputedStyle::default();
    abs_style.position = 2; // position: absolute
    abs_style.insets[3] = px(7); // left: 7px
    abs_style.insets[0] = px(5); // top: 5px
    abs_style.width = px(20);
    abs_style.height = px(10);

    d.begin();
    assert!(d
        .mount(
            root,
            None,
            LayoutKind::Container,
            &root_style,
            "",
            Some(Constraints::new(200 * 64, 200 * 64)),
        )
        .unwrap());
    assert!(d
        .mount(
            scroll,
            Some(root),
            LayoutKind::Scroll,
            &scroll_style,
            "",
            None
        )
        .unwrap());
    assert!(d
        .mount(
            section,
            Some(scroll),
            LayoutKind::Container,
            &section_style,
            "",
            None,
        )
        .unwrap());
    assert!(d
        .mount(
            sticky,
            Some(section),
            LayoutKind::Container,
            &sticky_style,
            "",
            None,
        )
        .unwrap());
    assert!(d
        .mount(
            abs,
            Some(sticky),
            LayoutKind::Container,
            &abs_style,
            "",
            None
        )
        .unwrap());
    let mut out = Vec::new();
    d.flush_sync(&text, &mut |delta| {
        out.push(delta);
        Ok(())
    })
    .unwrap();
    while !d.commit() {}
    let abs_rect = out.iter().rfind(|delta| delta.id == abs).unwrap().rect;
    assert_eq!(abs_rect, in_px(7, 5, 20, 10));
}

#[test]
fn tier2_reveals_an_auto_sized_button_with_a_fixed_width_label() {
    use exact_core_plan::{Admitted, StyleColumn};
    use exact_plan::EventKind;

    let plan = contract::compile(
        r#"component App:
  state show = false
  action reveal:
    show = true
  view:
    column:
      text "Heading" overflow-wrap="anywhere"
      button "Reveal" press=reveal testId="reveal"
      if show:
        button appearance="none" display="flex" testId="card":
          row:
            text "Item" flex=1
            text "A" width=18 testId="tag"
"#,
    )
    .unwrap();
    assert!(exact_core_link::plan_needs_tier2_text(&plan));
    let mut links = exact_core_link::dynamic(StyleColumn::Web);
    links.layout = Some(|| {
        let shaper = Rc::new(RefCell::new(exact_layout::DeterministicShaper::default()));
        exact_core_layout::attach_shaper(exact_core_layout::driver_flex_buttons_tier2(), shaper)
            .unwrap()
    });
    let mut session = Admitted::<true, { u32::MAX }>::new(plan, links)
        .unwrap()
        .boot(1, Constraints::new(390 * 64, 844 * 64), "/", 0.0)
        .unwrap();
    assert!(session.target("card").is_none());
    let reveal = session.target("reveal").unwrap();
    session.dispatch(reveal, EventKind::Press, None).unwrap();
    let card = rect(session.core(), session.target("card").unwrap());
    let tag = session.target("tag").unwrap();
    assert!(card.width > 0 && card.height > 0);
    assert_eq!(rect(session.core(), tag).width, 18 * 64);
    assert!(session.core().glyph_lines(tag).is_some());
}

#[test]
fn tile_caption_uses_its_own_positioned_button_in_a_row() {
    let mut s = CoreSession::new(1);
    let shaper = Rc::new(RefCell::new(exact_layout::DeterministicShaper::default()));
    s.set_layout_driver(Some(exact_core_layout::driver_all_with_inline(shaper)));
    let tile = |width| {
        site(&[
            (StylePropId::WIDTH, width),
            (StylePropId::HEIGHT, px(96)),
            (StylePropId::POSITION, StyleValue::Keyword(1)),
        ])
    };
    let (button, caption) = s
        .turn(|t| {
            let row = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(360 * 64, 100 * 64),
                site(&[
                    (StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
                    (
                        StylePropId::FLEX_DIRECTION,
                        StyleValue::FlexDirection(FlexDirection::Row),
                    ),
                ]),
            )?;
            t.layout_node(
                "",
                Some(row),
                LayoutKind::Container,
                NONE,
                site(&[(StylePropId::WIDTH, px(90))]),
            )?;
            let button = t.layout_node("", Some(row), LayoutKind::ButtonBox, NONE, tile(px(90)))?;
            let caption = t.layout_node(
                "Cell",
                Some(button),
                LayoutKind::Text,
                NONE,
                site(&[
                    (StylePropId::POSITION, StyleValue::Keyword(2)),
                    (StylePropId::LEFT, px(4)),
                    (StylePropId::TOP, px(6)),
                ]),
            )?;
            Ok((button, caption))
        })
        .unwrap();
    assert_eq!(rect(&s, button), in_px(90, 0, 90, 96));
    let label = rect(&s, caption);
    assert_eq!((label.x, label.y), (4 * 64, 6 * 64));
    assert!(label.width > 0 && label.height > 0);
    assert!(s.glyph_lines(caption).is_some());
    // A static button cannot supply the caption's containing block.
    let unpositioned = site(&[(StylePropId::WIDTH, px(90)), (StylePropId::HEIGHT, px(96))]);
    assert!(matches!(
        s.turn(|t| t.set_layout_style(button, unpositioned)),
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::LayoutRefused(LayoutRefusalKey::Fragmentation)
        )))
    ));
    assert_eq!(rect(&s, caption), label);
}

#[test]
fn tile_caption_recomputes_its_percentage_from_the_fixed_button() {
    let mut s = CoreSession::new(1);
    let shaper = Rc::new(RefCell::new(exact_layout::DeterministicShaper::default()));
    s.set_layout_driver(Some(exact_core_layout::driver_all_with_inline(shaper)));
    let tile = |width| site(&[(StylePropId::WIDTH, width), (StylePropId::HEIGHT, px(96))]);
    let (button, caption) = s
        .turn(|t| {
            let button = t.layout_node(
                "",
                None,
                LayoutKind::ButtonBox,
                Constraints::new(360 * 64, 120 * 64),
                tile(px(160)),
            )?;
            let caption = t.layout_node(
                "One two three",
                Some(button),
                LayoutKind::Text,
                NONE,
                site(&[(StylePropId::WIDTH, StyleValue::Percent(5000))]),
            )?;
            Ok((button, caption))
        })
        .unwrap();
    assert_eq!(rect(&s, caption).width, 80 * 64);
    s.turn(|t| t.set_layout_style(button, tile(px(100))))
        .unwrap();
    assert_eq!(rect(&s, caption).width, 50 * 64);
    assert!(matches!(
        s.turn(|t| t.set_layout_style(button, tile(StyleValue::Auto))),
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::LayoutRefused(LayoutRefusalKey::Fragmentation)
        )))
    ));
    assert_eq!(rect(&s, caption).width, 50 * 64);
}
