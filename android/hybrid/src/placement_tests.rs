use crate::{FixedMeasure, Session};
use exact_core_plan::PlacementAck;
use exact_engine_api::{SafeAreaInsets, Viewport};
use exact_scene::{ScrollPlacement, Target};

struct Chat {
    session: Session,
}

impl Chat {
    fn open(count: usize, options: &str) -> Self {
        let source = include_str!("../tests/fixtures/list-placement/app.contract")
            .replace("state count = 200", &format!("state count = {count}"))
            .replace(r#"scroll-start="end" scrollFollowEnd=true"#, options);
        let plan = contract::compile(&source).unwrap();
        assert!(exact_core_plan::lists::places(&plan));
        exact_core_link::emit(&plan).expect("the product emitter admits the same host as boot");
        let session = Session::boot(
            &plan.encode(),
            1,
            Viewport {
                width: 320.,
                height: 640.,
                font: 16.,
            },
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut chat = Self { session };
        chat.take();
        chat
    }

    fn target(&self, name: &str) -> Target {
        let id = self
            .session
            .test_ids
            .iter()
            .find_map(|(&id, s)| (s == name).then_some(id))
            .unwrap();
        let snapshot = self.session.snapshot();
        Target::new(
            snapshot.header.revision,
            id,
            snapshot.item(id).unwrap().node.generation,
        )
    }

    fn row(&self) -> Option<ScrollPlacement> {
        self.session
            .snapshot()
            .row::<ScrollPlacement>(self.target("feed").node)
            .map(|(row, _)| *row)
    }

    fn take(&mut self) {
        let Some(bytes) = self.session.take_and_acknowledge_delta() else {
            assert!(
                self.session.last_error().is_empty(),
                "{}",
                self.session.last_error()
            );
            return;
        };
        let target = self.target("feed");
        let mut expected = b"EXLP".to_vec();
        for word in [1, target.node, target.generation] {
            expected.extend_from_slice(&word.to_le_bytes());
        }
        if let Some(row) = self.row() {
            for word in [
                row.sequence,
                row.input_epoch,
                row.kind,
                row.run,
                row.total.to_bits(),
            ] {
                expected.extend_from_slice(&word.to_le_bytes());
            }
        } else {
            expected.extend_from_slice(&0u32.to_le_bytes());
        }
        assert!(
            bytes.ends_with(&expected),
            "the wire lost a mount or request"
        );
    }

    fn press(&mut self, name: &str) {
        let button = self.target(name);
        assert!(self
            .session
            .press(button.revision, button.node, button.generation, 1));
        self.take();
    }

    fn answer(&mut self, row: Option<ScrollPlacement>, epoch: u32, offset: f64, cancelled: bool) {
        let target = self.target("feed");
        self.session.placement_answer(
            target,
            PlacementAck {
                sequence: row.map_or(0, |row| row.sequence),
                epoch,
                run: row.map_or(0, |row| row.run),
                applied: row.map_or(0., |row| f64::from(row.total)),
                offset,
                cancelled,
            },
        );
        self.take();
    }

    fn scroll(&mut self, offset: f64, maximum: f64, live: bool) {
        let target = self.target("feed");
        self.session
            .list_scroll(target, offset, maximum, live, !live, 2);
        self.take();
    }
}

#[test]
fn the_first_nonempty_window_opens_at_its_measured_end_and_tracks_only_a_pinned_reader() {
    for count in [0, 200] {
        let mut chat = Chat::open(count, r#"scroll-start="end" scrollFollowEnd=true"#);
        if count == 0 {
            assert_eq!(chat.row(), None);
            chat.press("fill");
        }
        let first = chat.row().unwrap();
        assert_eq!((first.kind, first.sequence), (0, 1));
        chat.target("item-199");
        chat.answer(Some(first), 0, 7800., false);
        assert_eq!(chat.row(), None);
        assert!(chat.session.take_delta().is_none());
        chat.press("add");
        let next = chat.row().unwrap();
        assert_eq!(next.kind, 0);
        assert!(next.sequence > first.sequence);
        chat.answer(Some(next), 0, 7840., false);
        chat.answer(None, 1, 7840., false);
        chat.scroll(7838., 7840., false);
        chat.answer(None, 1, 7838., false);
        chat.press("add");
        assert_eq!(chat.row(), None);
    }
}

#[test]
fn start_alone_never_follows_and_a_short_following_page_tracks_first_overflow() {
    let mut chat = Chat::open(20, r#"scroll-start="end""#);
    chat.answer(chat.row(), 0, 600., false);
    chat.press("add");
    assert_eq!(chat.row(), None);
    let mut chat = Chat::open(5, "scrollFollowEnd=true");
    chat.press("add");
    assert_eq!(chat.row().map(|r| r.kind), Some(0));
}

#[test]
fn a_live_reader_defers_the_end_and_cancels_the_old_epoch() {
    let mut chat = Chat::open(200, r#"scroll-start="end" scrollFollowEnd=true"#);
    let stale = chat.row().unwrap();
    chat.answer(None, 1, 0., false);
    chat.answer(Some(stale), 1, 0., true);
    chat.scroll(400., 7800., true);
    chat.press("add");
    assert_eq!(chat.row(), None);
    chat.scroll(400., 7840., false);
    chat.answer(None, 1, 400., false);
    assert_eq!(chat.row(), None);
    chat.answer(None, 2, 400., false);
    chat.scroll(7840., 7840., true);
    chat.press("add");
    assert_eq!(chat.row(), None);
    chat.scroll(7840., 7880., false);
    chat.answer(None, 2, 7840., false);
    assert_eq!(
        chat.row().map(|row| (row.kind, row.input_epoch)),
        Some((0, 2))
    );
}

#[test]
fn two_prepends_keep_the_latest_total_across_a_late_answer_and_a_stale_mount() {
    let mut chat = Chat::open(200, "");
    chat.scroll(400., 7800., false);
    chat.press("prepend");
    let first = chat.row().unwrap();
    chat.press("prepend");
    let next = chat.row().unwrap();
    assert_eq!((first.kind, first.total, next.total), (1, 40., 80.));
    assert_eq!(first.run, next.run);
    chat.answer(Some(first), 0, 440., false);
    let mut reused = chat.target("feed");
    reused.generation = reused.generation.wrapping_add(1);
    chat.session.placement_answer(
        reused,
        PlacementAck {
            sequence: next.sequence,
            epoch: 0,
            run: next.run,
            applied: 80.,
            offset: 480.,
            cancelled: false,
        },
    );
    chat.take();
    assert_eq!(chat.row(), Some(next));
    chat.answer(Some(next), 0, 480., false);
    chat.scroll(480., 7880., false);
    assert_eq!(chat.row(), None);
}

#[test]
fn a_streaming_row_changes_the_measured_end_before_the_flight_is_acknowledged() {
    // Row 180 is last. Its key and the number of rows stay constant.
    let mut chat = Chat::open(181, r#"scroll-start="end" scrollFollowEnd=true"#);
    chat.answer(chat.row(), 0, 7040., false);
    let button = chat.target("grow");
    assert!(chat
        .session
        .press(button.revision, button.node, button.generation, 1));
    assert!(chat.session.take_delta().is_some());
    let row = chat.row().unwrap();
    let target = chat.target("feed");
    assert_eq!(row.kind, 0);
    // Kotlin commits the placement, posts its echo and only then acknowledges the delta.
    chat.answer(Some(row), 0, 7060., false);
    chat.session
        .list_scroll(target, 7060., 7060., false, false, 2);
    assert!(chat.session.acknowledge_in_flight());
    chat.take();
    assert_eq!(chat.row(), None);
    assert!(chat.session.take_delta().is_none());
}

#[test]
fn a_late_measurement_above_the_reader_is_paid_once() {
    let mut chat = Chat::open(200, "");
    chat.scroll(7800., 7800., true);
    chat.scroll(7300., 7800., false);
    chat.target("item-180");
    chat.press("grow");
    let row = chat.row().unwrap();
    assert_eq!((row.kind, row.total), (1, 20.));
    chat.answer(Some(row), 0, 7320., false);
    chat.scroll(7320., 7820., false);
    assert_eq!(chat.row(), None);
}

#[test]
fn an_authored_top_report_mounts_the_requested_window_without_a_gesture() {
    let mut chat = Chat::open(200, "scrollTop=1600");
    let feed = chat.target("feed");
    let (position, _) = chat
        .session
        .snapshot()
        .row::<exact_scene::ScrollPosition>(feed.node)
        .unwrap();
    assert_eq!((position.axes, position.top), (2, 1600.));
    chat.session
        .list_scroll(feed, 1600., 7800., false, false, 2);
    chat.take();
    chat.target("item-40");
    assert_eq!(chat.row(), None);
    assert!(chat.session.take_delta().is_none());
}

#[test]
fn an_authored_jump_supersedes_a_prepend_and_passive_follow_once() {
    for offset in [400., 7800.] {
        let mut chat = Chat::open(
            200,
            "scrollFollowEnd=true scrollTop=(before == 0 ? 0 : 1600)",
        );
        chat.scroll(offset, 7800., true);
        chat.scroll(offset, 7800., false);
        chat.press("prepend");
        let feed = chat.target("feed");
        let (position, _) = chat
            .session
            .snapshot()
            .row::<exact_scene::ScrollPosition>(feed.node)
            .unwrap();
        assert_eq!((position.axes, position.top), (2, 1600.));
        assert_eq!(
            chat.row(),
            None,
            "passive placement overrode the jump from {offset}"
        );
        chat.session
            .list_scroll(feed, 1600., 7840., false, false, 2);
        chat.take();
        chat.target("item-40");
        chat.press("add");
        assert_eq!(chat.row(), None, "the jump left the reader pinned");
        chat.press("prepend");
        assert_eq!(chat.row().map(|r| (r.kind, r.total)), Some((1, 40.)));
    }
}

#[test]
fn the_initial_top_does_not_cancel_the_first_measured_end() {
    for count in [200, 0] {
        let mut chat = Chat::open(
            count,
            r#"scroll-start="end" scrollFollowEnd=true scrollTop=0"#,
        );
        if count == 0 {
            assert_eq!(chat.row(), None);
            chat.press("fill");
        }
        let first = chat
            .row()
            .expect("the initial top displaced the starting end");
        assert_eq!(first.kind, 0);
        chat.answer(Some(first), 0, 7800., false);
        chat.press("add");
        assert_eq!(chat.row().map(|r| r.kind), Some(0));
    }
}
