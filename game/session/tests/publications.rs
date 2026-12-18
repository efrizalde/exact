use exact_game_core::*;
use exact_game_render_core::Renderer;
use exact_game_session::{Origin, PublicationReader, Session};

const NAMES: [&str; 32] = [
    "p00", "p01", "p02", "p03", "p04", "p05", "p06", "p07", "p08", "p09", "p10", "p11", "p12",
    "p13", "p14", "p15", "p16", "p17", "p18", "p19", "p20", "p21", "p22", "p23", "p24", "p25",
    "p26", "p27", "p28", "p29", "p30", "p31",
];
#[derive(Clone, Copy, Default, Data)]
struct Count(u32);
components! { resources: [Count] }
struct Counter<const N: usize>;
impl<const N: usize> Game for Counter<N> {
    type Args = bool;
    fn registration() -> Registration {
        Registration::new().list(list()).list(publish::list())
    }
    fn setup(w: &mut World, _: &bool) {
        w.insert_resource(Count::default());
    }
    fn tick(w: &mut World, input: &Input, rapid: &bool) {
        if input
            .messages()
            .iter()
            .any(|m| m.topic == "publication-feedback")
        {
            w.resource_mut::<Count>().0 += 1;
        }
        if *rapid || (w.tick().0 + 1).is_multiple_of(120) {
            w.resource_mut::<Count>().0 += 1;
        }
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let count = out.resource::<Count>(w);
            for name in &NAMES[..N] {
                out.look(Publish::new(Publication::<u32>::named(name), &count.0));
            }
        });
    }
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(4.0)));
    }
}
fn session<const N: usize>(rapid: bool) -> Session {
    session_with::<N>(rapid, |_| {})
}
fn session_with<const N: usize>(rapid: bool, producers: fn(&mut Renderer)) -> Session {
    let mut s = Session::new(1, 1);
    s.make(|| {
        Ok(Origin::of::<Counter<N>>(
            Identity::default(),
            data::encode(&rapid),
            1,
            producers,
        ))
    })
    .unwrap();
    s.attach(ViewId(0), [64.0, 64.0], 1.0).unwrap();
    s
}
fn take(s: &mut Session, reader: &mut PublicationReader) -> Vec<(&'static str, u32)> {
    let mut got = vec![];
    s.take_publications(reader, &mut |p| {
        got.push((p.name(), data::decode(p.bytes().unwrap()).unwrap()))
    })
    .unwrap();
    got
}

#[test]
fn a_producer_deadline_keeps_a_live_counter_running_without_input() {
    use exact_game_render_core::{
        Changes, Pass, Pipeline, Producer, Records, Registrar, Reported, Role, ViewMath,
    };

    struct Waves {
        moving: bool,
    }
    impl Producer for Waves {
        fn register(&mut self, r: &mut Registrar<'_>) {
            r.name("waves");
            r.deadline();
            r.pipeline(Pipeline::new(Role::DepthOnly, "unused", &[]));
        }
        fn until(&self, _: ViewId) -> Option<Tick> {
            self.moving.then_some(Tick(u64::MAX))
        }
        fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {}
        fn draw(&self, _: Role, _: &mut Pass<'_>) {}
        fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    }

    fn run<const MOVING: bool>() {
        let mut s = session_with::<1>(true, |renderer| {
            renderer.add(Waves { moving: MOVING });
        });
        let mut reader = s.publications();
        let mut now = 0;
        for count in 0..=8 {
            let turn = s.live(now).unwrap();
            assert!(!MOVING || turn.draw, "no frame requested at tick {count}");
            if turn.draw {
                s.frame(ViewId(0), turn.phase).unwrap();
            }
            assert_eq!(take(&mut s, &mut reader), [("p00", count)]);
            if s.rest(false) {
                break;
            }
            now += s.clock().until_next().as_nanos() as u64;
        }
        assert_eq!(s.clock().resting(), !MOVING);
    }
    run::<true>();
    run::<false>();
}

fn changes<const N: usize>(every_frame: bool) {
    let mut s = session::<N>(false);
    let mut reader = s.publications();
    assert_eq!(take(&mut s, &mut reader).len(), N);
    let mut callbacks = 0;
    for _ in 0..600 {
        s.advance(1).unwrap();
        if every_frame {
            reader = s.publications();
        }
        callbacks += take(&mut s, &mut reader).len();
    }
    assert_eq!(callbacks, 5 * N, "only five changed records per name");
}
#[test]
fn told_only_on_change_at_one_and_thirty_two_names() {
    changes::<1>(false);
    changes::<32>(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_every_frame_is_refused() {
    assert!(std::panic::catch_unwind(|| changes::<32>(true)).is_err());
}
#[test]
fn attach_load_and_rollback_restate_current_values() {
    let mut s = session::<1>(true);
    s.advance(3).unwrap();
    let mut reader = s.publications();
    assert_eq!(take(&mut s, &mut reader), vec![("p00", 3)]);
    let save = s.save().unwrap();
    s.load(&save).unwrap();
    assert_eq!(
        take(&mut s, &mut reader),
        vec![("p00", 3)],
        "load restates equal bytes"
    );
    s.hold().unwrap();
    s.advance(2).unwrap();
    assert_eq!(take(&mut s, &mut reader), vec![("p00", 5)]);
    s.rewind().unwrap();
    assert_eq!(take(&mut s, &mut reader), vec![("p00", 3)]);
    let mut fresh = session::<1>(true);
    fresh.load(&save).unwrap();
    let mut new = fresh.publications();
    assert_eq!(take(&mut fresh, &mut new), vec![("p00", 3)]);
}
#[test]
fn a_slow_reader_takes_only_the_latest() {
    fn run<const N: usize>() {
        let mut s = session::<N>(true);
        let mut reader = s.publications();
        take(&mut s, &mut reader);
        for _ in 0..1_000 {
            s.advance(1).unwrap();
        }
        let got = take(&mut s, &mut reader);
        assert_eq!(got.len(), N);
        assert!(got.iter().all(|(_, value)| *value == 1_000));
        assert!(take(&mut s, &mut reader).is_empty());
        #[cfg(debug_assertions)]
        {
            assert_eq!(reader.retained(), (N, 4 * N));
            assert_eq!(s.sim().unwrap().looks().len(), N);
        }
    }
    run::<1>();
    run::<32>();
}

#[test]
fn a_slow_reader_does_not_repeat_unchanged_bytes() {
    let mut s = session::<1>(false);
    let mut reader = s.publications();
    take(&mut s, &mut reader);
    s.advance(30).unwrap();
    assert!(take(&mut s, &mut reader).is_empty());
}
fn isolated(feedback: bool) {
    let (mut shown, mut silent) = (session::<32>(true), session::<0>(true));
    let mut reader = shown.publications();
    let mut a = exact_game_replay::Recorder::start(shown.sim().unwrap(), 1).unwrap();
    let mut b = exact_game_replay::Recorder::start(silent.sim().unwrap(), 1).unwrap();
    for _ in 0..120 {
        shown.advance(1).unwrap();
        silent.advance(1).unwrap();
        let records = take(&mut shown, &mut reader);
        if feedback && !records.is_empty() {
            shown
                .input(InputEvent {
                    at: shown.next_tick().unwrap(),
                    player: Player(0),
                    kind: InputKind::Message(Inbound {
                        topic: "publication-feedback".into(),
                        payload: data::encode(&records[0].1),
                    }),
                })
                .unwrap();
        }
        a.observe(shown.sim().unwrap()).unwrap();
        b.observe(silent.sim().unwrap()).unwrap();
        assert_eq!(shown.hash().unwrap(), silent.hash().unwrap());
        assert_eq!(shown.save().unwrap(), silent.save().unwrap());
    }
    assert_eq!(a.finish().unwrap().encode(), b.finish().unwrap().encode());
}
#[cfg(debug_assertions)]
#[test]
fn unchanged_presentation_writes_no_publications_at_two_sizes() {
    fn run<const N: usize>() {
        let mut s = session::<N>(false);
        s.sim().unwrap().reset_counters();
        s.advance(10).unwrap();
        assert_eq!(s.sim().unwrap().counters().look_rows_written(), 0);
    }
    run::<1>();
    run::<32>();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_excess_present_work_is_refused() {
    let refused = std::panic::catch_unwind(|| {
        let mut s = session::<32>(false);
        s.sim().unwrap().inject(Fault::RerunEveryScope);
        s.sim().unwrap().reset_counters();
        s.advance(10).unwrap();
        assert_eq!(s.sim().unwrap().counters().look_rows_written(), 0);
    });
    assert!(refused.is_err());
}

#[cfg(debug_assertions)]
#[test]
fn seeded_change_only_consumer_misses_reload() {
    let refused = std::panic::catch_unwind(|| {
        let mut s = session::<1>(false);
        let mut reader = s.publications();
        let before = take(&mut s, &mut reader);
        let save = s.save().unwrap();
        s.load(&save).unwrap();
        let after = take(&mut s, &mut reader)
            .into_iter()
            .filter(|p| !before.contains(p))
            .collect::<Vec<_>>();
        assert_eq!(after, vec![("p00", 0)], "reload must restate equal bytes");
    });
    assert!(refused.is_err());
}

#[test]
fn publications_change_neither_hash_nor_save_or_capsule() {
    isolated(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_publication_feedback_is_refused() {
    assert!(std::panic::catch_unwind(|| isolated(true)).is_err());
}

struct Conditional;
impl Game for Conditional {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list()).list(publish::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Count(0));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        w.resource_mut::<Count>().0 += 1;
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            if out.resource::<Count>(w).0.is_multiple_of(2) {
                out.look(Publish::new(Publication::<u32>::named("banner"), &7));
            }
        });
    }
    fn view(_: &Read, _: &mut ViewTick) {}
}
#[test]
fn an_omitted_publication_has_a_last_notification() {
    let mut s = Session::new(1, 1);
    s.make(|| {
        Ok(Origin::of::<Conditional>(
            Identity::default(),
            data::encode(&()),
            1,
            |_| {},
        ))
    })
    .unwrap();
    s.attach(ViewId(0), [64.0, 64.0], 1.0).unwrap();
    let mut reader = s.publications();
    let mut names = Vec::new();
    s.take_publications(&mut reader, &mut |p| names.push(p.name().to_owned()))
        .unwrap();
    assert_eq!(names, ["banner"]);
    names.clear();
    s.advance(1).unwrap();
    s.take_publications(&mut reader, &mut |p| names.push(p.name().to_owned()))
        .unwrap();
    assert_eq!(names, ["banner"], "omission withdraws the host's value");
}

#[test]
fn reset_withdraws_absent_names_and_equal_bytes_publish_after_a_gap() {
    let mut s = Session::new(1, 1);
    s.make(|| {
        Ok(Origin::of::<Conditional>(
            Identity::default(),
            data::encode(&()),
            1,
            |_| {},
        ))
    })
    .unwrap();
    s.attach(ViewId(0), [64.0, 64.0], 1.0).unwrap();
    let mut reader = s.publications();
    let mut second = s.publications();
    let take = |s: &mut Session, r: &mut PublicationReader| {
        let mut rows = Vec::new();
        s.take_publications(r, &mut |p| {
            rows.push((p.name(), p.bytes().map(|b| data::decode::<u32>(b).unwrap())))
        })
        .unwrap();
        rows
    };
    assert_eq!(take(&mut s, &mut reader), [("banner", Some(7))]);
    assert_eq!(take(&mut s, &mut second), [("banner", Some(7))]);
    s.advance(1).unwrap();
    let hidden = s.save().unwrap();
    assert_eq!(take(&mut s, &mut reader), [("banner", None)]);
    assert_eq!(take(&mut s, &mut second), [("banner", None)]);
    s.advance(1).unwrap();
    assert_eq!(take(&mut s, &mut reader), [("banner", Some(7))]);
    s.load(&hidden).unwrap();
    assert_eq!(take(&mut s, &mut reader), [("banner", None)]);
    assert!(take(&mut s, &mut reader).is_empty());
    s.hold().unwrap();
    s.advance(1).unwrap();
    assert_eq!(take(&mut s, &mut reader), [("banner", Some(7))]);
    s.rewind().unwrap();
    assert_eq!(take(&mut s, &mut reader), [("banner", None)]);
}

#[test]
fn an_unread_gap_republishes_equal_bytes() {
    let mut s = Session::new(1, 1);
    s.make(|| {
        Ok(Origin::of::<Conditional>(
            Identity::default(),
            data::encode(&()),
            1,
            |_| {},
        ))
    })
    .unwrap();
    s.attach(ViewId(0), [64.0, 64.0], 1.0).unwrap();
    let mut reader = s.publications();
    assert_eq!(take(&mut s, &mut reader), [("banner", 7)]);
    for _ in 0..2 {
        s.advance(1).unwrap();
    }
    assert_eq!(take(&mut s, &mut reader), [("banner", 7)]);
}
