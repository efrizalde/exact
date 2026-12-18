//! The core's layout driver over one page, called as the core calls it in a turn.
use exact_core::layout_seam::{Constraints, LayoutDelta, LayoutDriver, LayoutKind, TextSource};
use exact_core::style_ir::{self, ComputedStyle, StyleValue};
use exact_core::SlotId;
use exact_core_layout::CoreLayoutDriver;
use exact_layout::*;

const ROWS: u32 = 40;
/// The children of the box whose unmount takes several calls.
const WIDE: u32 = 150;

pub fn viewport(width: i32) -> Constraints {
    Constraints::new(width * 64, 844 * 64)
}

fn px(n: i32) -> StyleValue {
    StyleValue::Length(n * 64)
}

/// A flex row of a fixed size: a boundary that holds when its text changes.
fn row(padding: i32) -> ComputedStyle {
    let mut s = ComputedStyle::default();
    s.display = style_ir::Display::Flex;
    (s.width, s.height) = (px(200), px(24));
    s.padding[0] = px(padding);
    s
}

pub struct Stage {
    pub driver: CoreLayoutDriver,
    pub root: SlotId,
    pub rows: Vec<SlotId>,
    pub texts: Vec<SlotId>,
    pub wide: SlotId,
    pub kids: Vec<SlotId>,
    /// A button, and the caption in it.
    pub button: SlotId,
    pub caption: SlotId,
    next: u32,
}

impl Stage {
    /// Every box mounted and laid out in a turn kept.
    pub fn new() -> Stage {
        let mut stage = Stage {
            driver: exact_core_layout::inspectable_driver(),
            root: SlotId::initial(1),
            rows: vec![],
            texts: vec![],
            wide: SlotId::initial(1),
            kids: vec![],
            button: SlotId::initial(1),
            caption: SlotId::initial(1),
            next: 1,
        };
        stage.driver.begin();
        let plain = ComputedStyle::default();
        stage.root = stage.mount(None, LayoutKind::Container, &plain, "");
        let page = stage.root;
        for at in 0..ROWS {
            let above = stage.mount(Some(page), LayoutKind::Container, &row(0), "");
            let text = stage.mount(Some(above), LayoutKind::Text, &plain, &format!("{at}"));
            stage.rows.push(above);
            stage.texts.push(text);
        }
        stage.wide = stage.mount(Some(page), LayoutKind::Container, &plain, "");
        for _ in 0..WIDE {
            let kid = stage.mount(Some(stage.wide), LayoutKind::Container, &row(1), "");
            stage.kids.push(kid);
        }
        stage.button = stage.mount(Some(page), LayoutKind::Button, &plain, "");
        stage.caption = stage.mount(Some(stage.button), LayoutKind::Text, &plain, "press");
        stage.flush(1);
        while !stage.driver.commit_step(&mut Budget::new(1)) {}
        stage
    }

    pub fn mount(
        &mut self,
        parent: Option<SlotId>,
        kind: LayoutKind,
        style: &ComputedStyle,
        text: &str,
    ) -> SlotId {
        let id = SlotId::initial(self.next);
        self.next += 1;
        let offer = parent.is_none().then(|| viewport(390));
        while !self
            .driver
            .mount(id, parent, kind, style, text, offer)
            .unwrap()
        {}
        id
    }

    /// The flush's deltas, each poll offered `units`.
    pub fn flush(&mut self, units: u32) -> Vec<LayoutDelta> {
        self.flush_until(units, usize::MAX).expect("the flush ends")
    }

    /// `flush`, dropped after `limit` polls where it has not answered by then.
    pub fn flush_until(&mut self, units: u32, limit: usize) -> Option<Vec<LayoutDelta>> {
        let (text, slices) = (TextSource::default(), LayoutCheckpoints::default());
        let mut deltas = vec![];
        let mut emit = |delta| {
            deltas.push(delta);
            Ok(())
        };
        let mut work = Box::pin(self.driver.flush_at(&text, &mut emit, &slices));
        let answer =
            (0..limit).find_map(
                |_| match slices.poll(work.as_mut(), &mut Budget::new(units)) {
                    std::task::Poll::Ready(answer) => Some(answer),
                    std::task::Poll::Pending => None,
                },
            );
        drop(work);
        answer.map(|stats| {
            stats.expect("the flush is laid out");
            deltas
        })
    }

    /// The unmount of a box, polled to its end as the core does.
    pub fn unmount(&mut self, slot: SlotId) {
        while !self.driver.unmount(slot).unwrap() {}
    }

    /// The edits of a turn, one of each kind the core makes.
    pub fn edit(&mut self, turn: usize) {
        let page = self.root;
        self.driver
            .set_text(self.texts[0], "a longer text")
            .unwrap();
        self.driver.set_text(self.caption, "pressed").unwrap();
        for at in 1..ROWS as usize {
            let style = row(1 + turn as i32 + at as i32 % 3);
            self.driver.set_style(self.rows[at], &style).unwrap();
        }
        let added = self.mount(Some(page), LayoutKind::Container, &row(2), "");
        self.mount(
            Some(added),
            LayoutKind::Text,
            &ComputedStyle::default(),
            "new",
        );
        self.driver
            .place_before(added, page, Some(self.rows[2 + turn]))
            .unwrap();
        let kind = [LayoutKind::Container, LayoutKind::Text][turn % 2];
        self.driver.set_kind(self.texts[5], kind).unwrap();
        let width = viewport(400 + turn as i32);
        self.driver.constrain_root(page, width).unwrap();
        self.driver.set_insets([0, 0, 0, 0]).unwrap();
        self.driver
            .set_env(&exact_core::layout_seam::LayoutEnv::default())
            .unwrap();
        self.driver.set_covered(self.texts[5], false).unwrap();
    }

    /// The canonical tree of each box that is a root, by its slot.
    pub fn trees(&self) -> Vec<(SlotId, CanonicalTree)> {
        let slots = (1..self.next).map(SlotId::initial);
        let laid_out = |slot| {
            let (job, key) = self.driver.solver_box(slot)?;
            let parent = job.tree().parent(key)?;
            let id = job.accepted_fragment(match job.tree().parent(parent) {
                None => parent,
                Some(_) => return None,
            })?;
            Some((slot, canonicalize_fragment_tree(job.arena(), id)))
        };
        slots.filter_map(laid_out).collect()
    }

    /// Drops the driver: a step of its owner at a time frees it, and nothing is left.
    pub fn drop_bounded(self) -> usize {
        let (job, _) = self
            .driver
            .solver_box(self.texts[0])
            .expect("a mounted box");
        let arena = job.arena().clone();
        let (owner, freed) = super::heap::freed(|| self.driver.retire());
        assert!(freed <= 64, "retire frees {freed} blocks");
        let steps = super::drops::drained(owner);
        assert_eq!(arena.fragment_count(), 0, "fragments of no job are left");
        steps
    }
}

#[test]
fn text_and_environment_edits_roll_back_together() {
    let mut stage = Stage::new();
    let text = stage.texts[0];
    stage.driver.set_env_revision(1);
    let before = (stage.trees(), stage.driver.state_text());
    stage.driver.begin();
    #[cfg(exact_button_metrics)]
    let symbol = stage.mount(
        Some(stage.button),
        LayoutKind::Image,
        &ComputedStyle::default(),
        "star",
    );
    let driver = &mut stage.driver;
    #[cfg(exact_button_metrics)]
    assert!(driver.set_button_symbol(symbol, "heart").unwrap());
    driver.set_and_retain_style(stage.rows[0], &row(4)).unwrap();
    driver.set_owner(text, None, Some((200 * 64, None)));
    driver.set_view_regions(text, 1, Some([[0; 4]; 4]));
    driver
        .set_root_font(style_ir::BodyFont::from_points(19.).unwrap())
        .unwrap();
    driver.set_text_reservation(text, Some("0000")).unwrap();
    assert!(driver.set_markdown(text, true).unwrap());
    #[cfg(any(exact_host_appkit, exact_button_metrics))]
    driver.remeasure_text();
    stage.flush(1);
    let _ = stage.driver.tight_text_width(text, 200 * 64, 1);
    assert_ne!(stage.driver.state_text(), before.1);
    while stage.driver.rollback_step(&mut Budget::new(1)).is_none() {}
    assert!(stage.trees() == before.0);
    assert_eq!(stage.driver.state_text(), before.1);
}
