use super::*;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Seed {
    #[default]
    None,
    Wait,
    PerItem,
    AcceptedWake,
    QuietDelay,
    LostWake,
    Reorder,
    Unbounded,
}
pub(super) fn wake_on_acceptance(seed: Seed, n: Option<&Notification>) -> bool {
    seed == Seed::AcceptedWake
        && matches!(
            n,
            Some(Notification::Verdict {
                verdict: Verdict::Accepted,
                ..
            })
        )
}
pub(super) fn quiet_delay(seed: Seed, n: Option<&Notification>) -> bool {
    seed == Seed::QuietDelay
        && matches!(
            n,
            Some(Notification::Verdict {
                verdict: Verdict::Delayed,
                ..
            })
        )
}
pub(super) fn after_drain<C>(s: &mut State<C>) {
    // A stale drain races a queued publication and leaves its wake marked as sent.
    if s.seed == Seed::LostWake && !s.queue.is_empty() {
        s.notified = true;
    }
}
pub(super) fn after_enqueue<C>(s: &mut State<C>) {
    if s.seed == Seed::Reorder && s.queue.len() > 1 {
        let last = s.queue.len() - 1;
        if matches!(s.queue[last].1, Call::Acknowledge(_)) {
            s.queue.swap(last - 1, last);
        }
    }
}
struct Probe {
    log: mpsc::Sender<String>,
    _log_rx: Option<Receiver<String>>,
    entered: mpsc::Sender<()>,
    release: Receiver<()>,
    slow: bool,
    retry_due: bool,
    queued: Option<Event>,
    revisions: Receiver<Revision>,
    // An engine need not be Send.
    _local: std::rc::Rc<()>,
}
impl Probe {
    fn record(&self, value: String) -> Verdict {
        self.log.send(value).unwrap();
        Verdict::Accepted
    }
}
impl Engine for Probe {
    type Capability = u64;
    fn info(_: &u64) -> CapabilityInfo {
        panic!("no work")
    }
    fn post(&mut self, e: Event) -> Verdict {
        self.queued = Some(e);
        Verdict::Queued
    }
    fn run(&mut self) -> Verdict {
        let Some(e) = self.queued.take() else {
            return Verdict::Idle;
        };
        if self.slow {
            self.slow = false;
            self.entered.send(()).unwrap();
            self.release.recv().unwrap();
            std::thread::sleep(Duration::from_millis(300));
        }
        if let Event::Clock { by_ms: Some(0.) } = e {
            if std::mem::take(&mut self.retry_due) {
                return Verdict::Delayed;
            }
        }
        self.record(format!("{e:?}"))
    }
    fn sync(&mut self, _: Question) -> Result<Answered, Verdict> {
        Ok(Answered::Texts(vec![]))
    }
    fn deliver(&mut self, c: &u64, _: Reply) -> Verdict {
        self.record(format!("deliver {c}"))
    }
    fn resize(&mut self, v: Viewport) -> Verdict {
        self.record(format!("resize {}", v.width))
    }
    fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        self.record(format!("ack {}", a.revision))
    }
    fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        self.record(format!("refuse {}", a.revision))
    }
    fn open(&mut self, u: &str) -> Result<String, Refusal> {
        self.record(format!("open {u}"));
        Ok(u.into())
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        let revision = self.revisions.try_recv().ok();
        if revision.as_ref().is_some_and(|r| r.utf8 == b"hold take") {
            self.entered.send(()).unwrap();
            self.release.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        Ok(revision)
    }
    fn take_work(&mut self) -> Vec<Work<u64>> {
        vec![]
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        vec![]
    }
    fn url(&self) -> String {
        "/previous".into()
    }
    fn turns(&self, _: u64) -> Vec<Turn> {
        vec![]
    }
}
struct Harness {
    worker: Worker<Probe>,
    wakes: Receiver<()>,
    log: Receiver<String>,
    entered: Receiver<()>,
    release: mpsc::Sender<()>,
    previous: Revision,
    sibling: mpsc::Sender<Revision>,
}
fn harness(capacity: usize, slow: bool, seed: Seed) -> Harness {
    let (wake, wakes) = channel();
    let (log_tx, log) = channel();
    let (enter, entered) = channel();
    let (release, released) = channel();
    let (sibling, revisions) = channel();
    sibling
        .send(Revision {
            utf8: b"previous".to_vec(),
            ..Revision::default()
        })
        .unwrap();
    let worker = Worker::start_with_window_events(
        capacity,
        move || Probe {
            log: log_tx,
            _log_rx: None,
            entered: enter,
            release: released,
            slow,
            retry_due: true,
            queued: None,
            revisions,
            _local: std::rc::Rc::new(()),
        },
        move || {
            let _ = wake.send(());
        },
        Some(|probe: &mut Probe, event| match event {
            WindowEvent::Page {
                focused,
                kept,
                restores,
            } => probe.record(format!("page {focused} {kept} {restores}")),
            #[cfg(exact_host_appkit)]
            WindowEvent::TextScale(scale) => probe.record(format!("scale {scale}")),
            WindowEvent::Inspector(visit, id, attached) => probe.record(format!(
                "inspector {visit} {} {} {attached}",
                id.node, id.generation
            )),
            WindowEvent::Column(id, sample, geometry) => probe.record(format!(
                "column {} {} {} {} {}",
                id.node,
                id.generation,
                sample.safe_area.top,
                geometry.0.presenter_safe.top,
                geometry.1.content_safe.top
            )),
            #[cfg(exact_host_appkit)]
            WindowEvent::PlaceLists(pixel) => probe.record(format!("place {pixel}")),
            WindowEvent::Sheet(id, sample, geometry) => probe.record(format!(
                "sheet {} {} {} {}",
                id.node, id.generation, sample.safe_area.top, geometry.presenter_safe.top
            )),
            WindowEvent::ScrollGeometry(rev, id, edges) => probe.record(format!(
                "scroll {rev} {} {} {:?}",
                id.node,
                id.generation,
                edges.map(|e| (e.adjusted.left, e.frame.y, e.content.height))
            )),
            WindowEvent::Owner(id, report) => probe.record(format!(
                "owner {} {} {:?}",
                id.node,
                id.generation,
                report.map(|s| s.safe_area.top)
            )),
            WindowEvent::ResizeWithInsets(v, safe, _) => {
                probe.record(format!("insets {} {}", v.width, safe.top))
            }
            WindowEvent::PresentedDialogs(stack) => probe.record(format!("dialogs {stack:?}")),
        }),
    )
    .unwrap();
    worker.mailbox.shared.state.lock().unwrap().seed = seed;
    worker.turns(0).unwrap();
    let previous = worker.drain().revision.unwrap().unwrap();
    while wakes.try_recv().is_ok() {}
    Harness {
        worker,
        wakes,
        log,
        entered,
        release,
        previous,
        sibling,
    }
}

#[test]
fn geometry_admission_is_fenced_from_the_start_of_a_take_until_drain() {
    let h = harness(8, false, Seed::None);
    h.sibling
        .send(Revision {
            utf8: b"hold take".to_vec(),
            ..Revision::default()
        })
        .unwrap();
    h.worker.mailbox().request_revision();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let sample = || h.worker.post_before_revision(Event::Press { node: 2 });
    assert_eq!(sample(), Err(Verdict::Dropped));
    let ordinary = h.worker.post(Event::Press { node: 1 }).unwrap();
    h.release.send(()).unwrap();
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(sample(), Err(Verdict::Dropped));
    assert!(h.worker.drain().revision.unwrap().is_some());
    barrier(&h.worker);
    assert_eq!(sample(), Ok(ordinary + 1));
    barrier(&h.worker);
    assert_eq!(
        h.log.try_iter().collect::<Vec<_>>(),
        ["Press { node: 1 }", "Press { node: 2 }"]
    );
}

#[test]
fn pending_input_and_unread_revisions_hold_close_review() {
    let h = harness(4, true, Seed::None);
    barrier(&h.worker);
    assert!(h.worker.is_settled());
    h.sibling.send(Revision::default()).unwrap();
    let first = h.worker.post(Event::Press { node: 1 }).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(!h.worker.is_settled());
    h.release.send(()).unwrap();
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(!h.worker.is_settled());
    h.sibling.send(Revision::default()).unwrap();
    let second = h.worker.post(Event::Press { node: 2 }).unwrap();
    barrier(&h.worker);
    assert_eq!(h.worker.drain().revision_through, first);
    assert!(!h.worker.is_settled());
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(h.worker.drain().revision_through, second);
    assert!(h.worker.is_settled());
}

#[cfg(not(exact_mac_replacements))]
#[test]
fn seeded_dialog_worker_publishes_without_reading_edit_holds() {
    let h = harness(4, false, Seed::None);
    // Poison the test-only slot. A dialog-only archive has no such state.
    h.worker.mailbox.shared.state.lock().unwrap().revision_holds = 1;
    h.sibling.send(Revision::default()).unwrap();
    let through = h.worker.set_presented_dialogs(vec![7]).unwrap();
    barrier(&h.worker);
    assert_eq!(h.log.try_recv().unwrap(), "dialogs [7]");
    let update = h.worker.drain();
    assert!(
        update.revision.unwrap().is_some(),
        "dialog publication consulted an edit hold"
    );
    assert_eq!(update.revision_through, through);
    assert!(h.worker.is_settled());
}

#[cfg(exact_mac_replacements)]
#[test]
fn a_command_batch_runs_each_turn_before_publishing_through_the_last() {
    let h = harness(4, false, Seed::None);
    let batch = h.worker.hold_revisions();
    h.sibling.send(Revision::default()).unwrap();
    h.worker.post(Event::Press { node: 1 }).unwrap();
    barrier(&h.worker);
    assert!(h.worker.drain().revision.unwrap().is_none());
    assert!(!h.worker.is_settled());
    let last = h.worker.post(Event::Press { node: 2 }).unwrap();
    barrier(&h.worker);
    assert_eq!(h.log.try_iter().count(), 2);
    assert!(h.worker.drain().revision.unwrap().is_none());
    drop(batch);
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    let published = h.worker.drain();
    assert!(published.revision.unwrap().is_some());
    assert_eq!(published.revision_through, last);
    assert!(h.worker.is_settled());
}

#[test]
fn sibling_wakes_an_idle_owner_without_overwriting_an_unread_frame() {
    let h = harness(1, false, Seed::None);
    for value in [1, 2] {
        h.sibling
            .send(Revision {
                utf8: vec![value],
                ..Revision::default()
            })
            .unwrap();
        h.worker.mailbox().request_revision();
        if value == 1 {
            h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
        }
    }
    assert_eq!(h.worker.drain().revision.unwrap().unwrap().utf8, [1]);
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(h.worker.drain().revision.unwrap().unwrap().utf8, [2]);
    assert!(h.log.try_recv().is_err());
}

fn barrier(w: &Worker<Probe>) {
    w.turns(0).unwrap();
}
fn reply() -> Reply {
    Reply::Failed {
        kind: FailureKind::Network,
        message: String::new(),
    }
}
fn viewport(n: u32) -> Viewport {
    Viewport {
        width: n as f32,
        height: 20.,
        font: 12.,
    }
}
fn ack(n: u64) -> Acknowledgement {
    Acknowledgement::new(1, n, 1)
}
fn latency(seed: Seed) -> Duration {
    let h = harness(2048, true, seed);
    // Release the deliberate slow turn before a potentially blocking mutation.
    h.release.send(()).unwrap();
    let start = Instant::now();
    h.worker.post(Event::Back).unwrap();
    let initial = start.elapsed();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let mut maximum = initial;
    let mut mailbox_maximum = Duration::ZERO;
    for i in 0..100 {
        let mut timed = |f: &mut dyn FnMut()| {
            let start = Instant::now();
            f();
            maximum = maximum.max(start.elapsed());
        };
        timed(&mut || {
            h.worker.post(Event::Press { node: i }).unwrap();
        });
        timed(&mut || {
            h.worker.deliver(i as u64, reply()).unwrap();
        });
        timed(&mut || {
            h.worker.resize(viewport(i + 1)).unwrap();
        });
        timed(&mut || {
            h.worker.acknowledge(ack(i as u64)).unwrap();
        });
        timed(&mut || {
            h.worker.refuse(ack(i as u64)).unwrap();
        });
        timed(&mut || {
            h.worker.open("/").unwrap();
        });
        let reads = Instant::now();
        timed(&mut || {
            assert_eq!(h.worker.url(), Some("/previous".into()));
            assert_eq!(h.previous.utf8, b"previous");
        });
        timed(&mut || {
            assert!(h.worker.take_revision().unwrap().is_none());
        });
        timed(&mut || {
            assert!(h.worker.take_work().is_empty());
        });
        timed(&mut || {
            assert!(h.worker.take_cancelled().is_empty());
        });
        mailbox_maximum = mailbox_maximum.max(reads.elapsed());
    }
    if seed == Seed::None {
        assert!(
            h.log.try_recv().is_err(),
            "the turn still runs while the host reads"
        );
        assert!(
            h.worker.drain().notifications.is_empty(),
            "no verdict before the turn ends"
        );
    }
    barrier(&h.worker);
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(h.worker.drain().notifications.iter().any(|n| matches!(
        n,
        Notification::Verdict {
            sequence: 1,
            verdict: Verdict::Accepted
        }
    )));
    println!("maximum mailbox batch (four reads), 100 batches: {mailbox_maximum:?}");
    assert!(mailbox_maximum < Duration::from_millis(5));
    println!("maximum host call over 1000 calls: {maximum:?}");
    maximum
}
#[test]
fn host_calls_do_not_wait_for_a_slow_turn() {
    assert!(latency(Seed::None) < Duration::from_millis(5));
}
#[test]
fn seeded_post_waits_for_a_turn() {
    assert!(latency(Seed::Wait) >= Duration::from_millis(300));
}

fn bounded(seed: Seed) -> bool {
    let h = harness(2, true, seed);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let first = h.worker.post(Event::Press { node: 1 }).unwrap();
    let reserved = h
        .worker
        .resize_with_insets(viewport(2), SafeAreaInsets::default());
    let second = h.worker.post(Event::Press { node: 2 }).unwrap();
    let start = Instant::now();
    let full = h.worker.post(Event::Press { node: 3 });
    let page = h.worker.set_window_page(false, true, 1);
    let dialogs = h.worker.set_presented_dialogs(vec![1]);
    let insets = h
        .worker
        .resize_with_insets(viewport(3), SafeAreaInsets::default());
    let elapsed = start.elapsed();
    h.release.send(()).unwrap();
    barrier(&h.worker);
    let notifications = h.worker.drain().notifications;
    let log: Vec<_> = h.log.try_iter().collect();
    reserved == Err(Verdict::QueueFull)
        && full == Err(Verdict::QueueFull)
        && page == Err(Verdict::QueueFull)
        && insets == Err(Verdict::QueueFull)
        && dialogs == Err(Verdict::QueueFull)
        && elapsed < Duration::from_millis(5)
        && log == ["Back", "Press { node: 1 }", "Press { node: 2 }"]
        && [first, second].iter().all(|s| {
            notifications
                .iter()
                .any(|n| matches!(n, Notification::Verdict { sequence, .. } if sequence == s))
        })
}
#[test]
fn a_full_queue_refuses_and_preserves_accepted_calls() {
    assert!(bounded(Seed::None));
}
#[test]
fn seeded_the_queue_grows_without_a_bound() {
    assert!(!bounded(Seed::Unbounded));
}

fn schedules() -> Vec<Vec<u64>> {
    let mut rng = 17u64;
    (0..1000)
        .map(|_| {
            (0..16)
                .map(|_| {
                    rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                    (rng >> 32) % 5
                })
                .collect()
        })
        .collect()
}
#[test]
fn generated_schedules_are_distinct_and_cover_all_adjacent_calls() {
    use std::collections::BTreeSet;
    let schedules = schedules();
    let distinct: BTreeSet<_> = schedules.iter().collect();
    println!("distinct schedules: {}", distinct.len());
    assert_eq!(distinct.len(), 1000);
    let pairs: BTreeSet<_> = schedules
        .iter()
        .flat_map(|s| s.windows(2).map(|p| (p[0], p[1])))
        .collect();
    assert!(
        pairs.contains(&(0, 2)),
        "a post immediately followed by acknowledgement"
    );
    assert_eq!(pairs.len(), 25);
}
fn ordered(seed: Seed) -> bool {
    let h = harness(128, true, seed);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    for (round, schedule) in schedules().into_iter().enumerate() {
        let mut expected = if round == 0 {
            vec!["Back".into()]
        } else {
            vec![]
        };
        for (i, call) in schedule.into_iter().enumerate() {
            let i = i as u32;
            match call {
                0 => {
                    h.worker.post(Event::Press { node: i }).unwrap();
                    expected.push(format!("Press {{ node: {i} }}"));
                }
                1 => {
                    h.worker.deliver(i as u64, reply()).unwrap();
                    expected.push(format!("deliver {i}"));
                }
                2 => {
                    h.worker.acknowledge(ack(i as u64)).unwrap();
                    expected.push(format!("ack {i}"));
                }
                3 => {
                    let key = i % 2 == 0;
                    h.worker.set_window_page(key, !key, i as u16).unwrap();
                    expected.push(format!("page {key} {} {i}", !key));
                    h.worker.set_presented_dialogs(vec![i, i + 1]).unwrap();
                    expected.push(format!("dialogs [{i}, {}]", i + 1));
                }
                _ => {
                    h.worker.resize(viewport(i)).unwrap();
                    expected.push(format!("resize {i}"));
                    let top = i + 1;
                    h.worker
                        .resize_with_insets(
                            viewport(i),
                            SafeAreaInsets {
                                top: top as f32,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    expected.push(format!("insets {i} {top}"));
                }
            }
        }
        if round == 0 {
            h.release.send(()).unwrap();
        }
        barrier(&h.worker);
        let got: Vec<_> = h.log.try_iter().collect();
        h.worker.drain();
        if got != expected {
            return false;
        }
    }
    true
}
#[test]
fn a_thousand_seeded_interleavings_keep_posting_order() {
    assert!(ordered(Seed::None));
}
#[test]
fn seeded_an_acknowledgement_overtakes_input() {
    assert!(!ordered(Seed::Reorder));
}
#[test]
fn two_posting_threads_keep_each_threads_order() {
    let h = harness(4096, false, Seed::None);
    std::thread::scope(|scope| {
        for lane in 0..2 {
            let w = &h.worker;
            scope.spawn(move || {
                for i in 0..1000 {
                    w.post(Event::Press {
                        node: lane * 1000 + i,
                    })
                    .unwrap();
                }
            });
        }
    });
    barrier(&h.worker);
    let all: Vec<u32> = h
        .log
        .try_iter()
        .map(|s| s.split_whitespace().nth(3).unwrap().parse().unwrap())
        .collect();
    for lane in 0..2 {
        assert_eq!(
            all.iter()
                .copied()
                .filter(|i| i / 1000 == lane)
                .collect::<Vec<_>>(),
            (lane * 1000..lane * 1000 + 1000).collect::<Vec<_>>()
        );
    }
}
fn coalesced(seed: Seed) -> bool {
    let h = harness(128, false, seed);
    assert!(h.wakes.try_recv().is_err());
    for _ in 0..40 {
        h.worker.open("/").unwrap();
    }
    barrier(&h.worker);
    let count = h.wakes.try_iter().count();
    assert_eq!(h.worker.drain().notifications.len(), 40);
    barrier(&h.worker);
    count == 1 && h.wakes.try_recv().is_err()
}
#[test]
fn exactly_one_wake_between_drains_and_none_for_idle() {
    assert!(coalesced(Seed::None));
}
#[test]
fn seeded_a_wake_per_item() {
    assert!(!coalesced(Seed::PerItem));
}

fn accepted_acknowledgements_are_quiet(seed: Seed) {
    for calls in [1, 8] {
        let h = harness(16, false, seed);
        let start = Instant::now();
        let sequences: Vec<_> = (0..calls)
            .map(|n| h.worker.acknowledge(ack(n)).unwrap())
            .collect();
        assert_eq!(
            h.worker.sync(Question::Sources),
            Ok(Answered::Texts(vec![]))
        );
        barrier(&h.worker);
        assert!(
            h.wakes.try_recv().is_err(),
            "an accepted acknowledgement woke the host"
        );
        let opened = h.worker.open("/").unwrap();
        h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
        let published = h.worker.drain();
        assert!(published.revision.unwrap().is_none());
        assert_eq!(published.notifications.len(), sequences.len() + 1);
        for (n, sequence) in published.notifications.iter().zip(sequences) {
            assert!(
                matches!(n, Notification::Verdict { sequence: got, verdict: Verdict::Accepted } if *got == sequence)
            );
        }
        assert!(
            matches!(published.notifications.last(), Some(Notification::Opened { sequence, .. }) if *sequence == opened)
        );
        println!(
            "{calls} accepted acknowledgements, 0 wakes before open: {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn accepted_acknowledgements_do_not_wake_or_latch_the_mailbox() {
    accepted_acknowledgements_are_quiet(Seed::None);
}

#[test]
#[should_panic(expected = "an accepted acknowledgement woke the host")]
fn seeded_an_accepted_acknowledgement_wakes() {
    accepted_acknowledgements_are_quiet(Seed::AcceptedWake);
}
fn stress(seed: Seed) -> bool {
    let h = harness(8, false, seed);
    for _ in 0..2000 {
        h.worker.drain();
        h.worker.open("/").unwrap();
        let raced = h.worker.drain().notifications.len();
        if h.wakes.recv_timeout(Duration::from_millis(100)).is_err() {
            return false;
        }
        barrier(&h.worker);
        if raced + h.worker.drain().notifications.len() != 1 {
            return false;
        }
    }
    true
}
#[test]
fn drains_racing_publication_never_lose_a_wake() {
    assert!(stress(Seed::None));
}
#[test]
fn seeded_a_wake_is_lost_after_a_drain() {
    assert!(drain_race(Seed::None));
    assert!(!drain_race(Seed::LostWake));
}
fn drain_race(seed: Seed) -> bool {
    let (tx, rx) = channel();
    let (release, wait) = channel();
    let (started, start) = channel();
    let w = Worker::start(
        8,
        move || {
            started.send(()).unwrap();
            wait.recv().unwrap();
            let (log, log_rx) = channel();

            let (entered, _) = channel();
            let (_, release) = channel();
            Probe {
                log,
                _log_rx: Some(log_rx),
                entered,
                release,
                slow: false,
                retry_due: true,
                queued: None,
                revisions: channel().1,
                _local: std::rc::Rc::new(()),
            }
        },
        move || {
            let _ = tx.send(());
        },
    )
    .unwrap();
    start.recv_timeout(Duration::from_secs(2)).unwrap();
    w.mailbox.shared.state.lock().unwrap().seed = seed;
    w.open("/").unwrap();
    w.drain();
    release.send(()).unwrap();
    w.turns(0).unwrap();
    assert_eq!(w.drain().notifications.len(), 1);
    rx.recv_timeout(Duration::from_millis(100)).is_ok()
}

#[test]
fn drop_reports_queued_input_through_the_retained_mailbox() {
    let h = harness(8, true, Seed::None);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let unrun = h.worker.post(Event::Press { node: 77 }).unwrap();
    let mailbox = h.worker.mailbox();
    let start = Instant::now();
    drop(h.worker);
    assert!(start.elapsed() < Duration::from_millis(5));
    h.release.send(()).unwrap();
    loop {
        h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
        if let Some(Notification::Stopped {
            unrun: got,
            panicked,
        }) = mailbox
            .drain()
            .notifications
            .into_iter()
            .find(|n| matches!(n, Notification::Stopped { .. }))
        {
            assert_eq!(got, [unrun]);
            assert!(!panicked);
            break;
        }
    }
    assert_eq!(h.log.try_iter().collect::<Vec<_>>(), ["Back"]);
}
mod shutdown;
mod slice;

#[test]
fn zero_capacity_is_refused_with_its_fix() {
    let result = Worker::<Probe>::start(0, || panic!("must refuse before construction"), || {});
    assert!(result
        .err()
        .unwrap()
        .to_string()
        .contains("positive queue capacity"));
}
#[test]
fn a_constructor_panic_reports_all_unrun_sequences_and_closes_admission() {
    let (tx, rx) = channel();
    let (release, wait) = channel();
    let w = Worker::<Probe>::start(
        8,
        move || {
            wait.recv().unwrap();
            panic!("seeded construction refusal")
        },
        move || {
            let _ = tx.send(());
        },
    )
    .unwrap();
    let sequence = w.post(Event::Back).unwrap();
    release.send(()).unwrap();
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(
        matches!(w.drain().notifications.as_slice(), [Notification::Stopped { unrun, panicked: true }] if *unrun == [sequence])
    );
    assert_eq!(w.post(Event::Back), Err(Verdict::Ended));
    assert_eq!(w.turns(0), Err(Verdict::Ended));
}

#[path = "tests/reader.rs"]
mod reader;

fn retry_due_clock(seed: Seed) {
    // The core engine reports Delayed when action.retry leaves a continuation due.
    let h = harness(8, false, seed);
    let clock = || Event::Clock { by_ms: Some(0.) };
    let delayed = h.worker.post(clock()).unwrap();
    barrier(&h.worker);
    assert_eq!(
        h.wakes.try_recv(),
        Ok(()),
        "a delayed clock did not wake for retry"
    );
    let batch = h.worker.drain();
    assert!(batch.revision.unwrap().is_none());
    assert!(batch.work.is_empty() && batch.cancelled.is_empty());
    assert!(
        matches!(&batch.notifications[..], [Notification::Verdict { sequence, verdict: Verdict::Delayed }]
        if *sequence == delayed)
    );

    let retried = h.worker.post(clock()).unwrap();
    barrier(&h.worker);
    assert_eq!(h.wakes.try_recv(), Err(mpsc::TryRecvError::Empty));
    let batch = h.worker.drain();
    assert!(
        matches!(&batch.notifications[..], [Notification::Verdict { sequence, verdict: Verdict::Accepted }]
        if *sequence == retried)
    );
}

#[test]
fn a_delayed_clock_wakes_for_retry() {
    retry_due_clock(Seed::None);
}

#[test]
#[should_panic(expected = "a delayed clock did not wake for retry")]
fn seeded_a_delayed_clock_stays_quiet() {
    retry_due_clock(Seed::QuietDelay);
}

#[test]
fn worker_shutdown_polls_engine_retire_step_to_completion() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Retiring {
        steps_left: usize,
        observed: Arc<AtomicUsize>,
    }
    impl Engine for Retiring {
        type Capability = ();
        fn info(_: &Self::Capability) -> CapabilityInfo {
            unreachable!()
        }
        fn post(&mut self, _: Event) -> Verdict {
            Verdict::Accepted
        }
        fn run(&mut self) -> Verdict {
            Verdict::Idle
        }
        fn sync(&mut self, _: Question) -> Result<Answered, Verdict> {
            Err(Verdict::AppRefused)
        }
        fn deliver(&mut self, _: &Self::Capability, _: Reply) -> Verdict {
            Verdict::Accepted
        }
        fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
            vec![]
        }
        fn take_cancelled(&mut self) -> Vec<Ticket> {
            vec![]
        }
        fn resize(&mut self, _: Viewport) -> Verdict {
            Verdict::Accepted
        }
        fn acknowledge(&mut self, _: Acknowledgement) -> Verdict {
            Verdict::Accepted
        }
        fn refuse(&mut self, _: Acknowledgement) -> Verdict {
            Verdict::Accepted
        }
        fn take_revision(&mut self) -> Result<Option<Revision>, String> {
            Ok(None)
        }
        fn open(&mut self, url: &str) -> Result<String, Refusal> {
            Ok(url.into())
        }
        fn url(&self) -> String {
            "/".into()
        }
        fn turns(&self, _: u64) -> Vec<Turn> {
            vec![]
        }
        fn retire_step(&mut self) -> bool {
            self.observed.fetch_add(1, Ordering::SeqCst);
            if self.steps_left > 0 {
                self.steps_left -= 1;
                false
            } else {
                true
            }
        }
    }
    let observed = Arc::new(AtomicUsize::new(0));
    let observed_worker = observed.clone();
    let (tx, rx) = channel();
    let w = Worker::start(
        4,
        move || Retiring {
            steps_left: 3,
            observed: observed_worker,
        },
        move || {
            let _ = tx.send(());
        },
    )
    .unwrap();
    let mailbox = w.mailbox();
    drop(w);
    loop {
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        if mailbox.drain().notifications.iter().any(|n| {
            matches!(
                n,
                Notification::Stopped {
                    panicked: false,
                    ..
                }
            )
        }) {
            break;
        }
    }
    assert_eq!(observed.load(Ordering::SeqCst), 4);
}

fn motion(generation: u32, revision: u64, offset: f64) -> Event {
    let target = exact_scene::Target::new(revision, 7, 1);
    let (record, value) = scroll_observation(1, generation, target, offset, 900., false);
    Event::Observed { record, value }
}

#[cfg(exact_host_appkit)]
#[test]
fn scroll_coalesce_publishes_the_finished_position_while_the_next_is_queued() {
    let h = harness(5, true, Seed::None);
    let first = h.worker.post_scroll_or_wake(motion(1, 4, 120.)).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let second = h.worker.post_scroll_or_wake(motion(1, 4, 240.)).unwrap();
    assert_eq!(
        h.worker.post_scroll_or_wake(motion(1, 4, 360.)).unwrap(),
        second
    );
    for value in [1, 2] {
        h.sibling
            .send(Revision {
                utf8: vec![value],
                ..Revision::default()
            })
            .unwrap();
    }
    h.release.send(()).unwrap();
    for (value, sequence) in [(1, first), (2, second)] {
        h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
        let shown = h.worker.drain();
        assert_eq!(shown.revision_through, sequence);
        assert_eq!(shown.revision.unwrap().unwrap().utf8, [value]);
    }
    assert_eq!(
        h.log.try_iter().collect::<Vec<_>>(),
        [
            format!("{:?}", motion(1, 4, 120.)),
            format!("{:?}", motion(1, 4, 360.))
        ]
    );
}

#[test]
fn scroll_coalesce_keeps_a_different_batch_together() {
    let target = exact_scene::Target::new(4, 7, 1);
    let (record, value) = scroll_observation(1, 1, target, 40., 900., true);
    for (next, barrier) in [
        (motion(2, 5, 40.), false),
        (motion(1, 3, 40.), false),
        (Event::Observed { record, value }, false),
        (motion(1, 5, 40.), true),
        #[cfg(not(exact_host_appkit))]
        (motion(1, 4, 40.), false),
    ] {
        let h = harness(5, true, Seed::None);
        h.worker.post_scroll_or_wake(motion(1, 4, 20.)).unwrap();
        h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
        let mut last = h.worker.post_scroll_or_wake(next).unwrap();
        if barrier {
            last = h.worker.post(Event::Back).unwrap();
        }
        h.sibling.send(Revision::default()).unwrap();
        h.release.send(()).unwrap();
        h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
        let shown = h.worker.drain();
        assert_eq!(shown.revision_through, last);
        assert!(shown.revision.unwrap().is_some());
    }
}

#[test]
fn scroll_coalesce_keeps_publication_generations_apart() {
    let h = harness(4, true, Seed::None);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let first = h.worker.post_scroll_coalesced(motion(2, 5, 10.)).unwrap();
    let newer = h.worker.post_scroll_coalesced(motion(2, 6, 20.)).unwrap();
    let stale = h.worker.post_scroll_coalesced(motion(1, 5, 30.)).unwrap();
    let older = h.worker.post_scroll_coalesced(motion(1, 4, 35.));
    let full = h.worker.post_scroll_coalesced(motion(3, 7, 40.));
    h.worker.acknowledge(ack(6)).unwrap();
    h.release.send(()).unwrap();
    barrier(&h.worker);
    assert_eq!(newer, first);
    assert_ne!(stale, newer, "a stale generation replaced live motion");
    assert_eq!(older, Err(Verdict::QueueFull));
    assert_eq!(full, Err(Verdict::QueueFull));
    assert_eq!(
        h.log.try_iter().collect::<Vec<_>>(),
        [
            "Back".into(),
            format!("{:?}", motion(2, 6, 20.)),
            format!("{:?}", motion(1, 5, 30.)),
            "ack 6".into()
        ]
    );
}

#[test]
fn scroll_coalesce_refused_time_keeps_the_last_accepted_sample() {
    let (release, wait) = channel();
    let (tx, log) = channel();
    let times = Mutex::new([10., 11., f64::NAN].into_iter());
    let worker = Worker::start_with_clock(
        2,
        move || {
            wait.recv_timeout(Duration::from_secs(2)).unwrap();
            Probe {
                log: tx,
                _log_rx: None,
                entered: channel().0,
                release: channel().1,
                slow: false,
                retry_due: false,
                queued: None,
                revisions: channel().1,
                _local: std::rc::Rc::new(()),
            }
        },
        || {},
        move || times.lock().unwrap().next().unwrap(),
        |probe, event, at| probe.record(format!("{at} {event:?}")),
    )
    .unwrap();
    let first = worker.post_scroll_coalesced(motion(1, 1, 10.)).unwrap();
    let newer = worker.post_scroll_coalesced(motion(1, 2, 20.)).unwrap();
    let refused = worker.post_scroll_coalesced(motion(1, 3, 300.));
    release.send(()).unwrap();
    barrier(&worker);
    assert_eq!(newer, first);
    assert_eq!(refused, Err(Verdict::AppRefused));
    assert_eq!(
        log.try_iter().collect::<Vec<_>>(),
        [format!("11 {:?}", motion(1, 2, 20.))]
    );
}

#[test]
fn scroll_coalesce_merges_only_contiguous_tail_and_reserves_settlement() {
    let h = harness(7, true, Seed::None);
    let scroll_ev = |node: u32, offset: &str| {
        let value = offset.as_bytes().to_vec();
        Event::Observed {
            record: Observation {
                session: 1,
                revision: 1,
                generation: 1,
                node,
                node_generation: 1,
                interaction: 0,
                kind: Observed::Scroll as u32,
                phase: Phase::Changed as u32,
                value_offset: 0,
                value_count: value.len() as u32,
            },
            value,
        }
    };
    // Block the worker thread on a slow event so queued events accumulate deterministically.
    h.worker.post(Event::Press { node: 99 }).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();

    // Two contiguous scrolls for node 7 coalesce into the latest offset (200), keeping one slot.
    let s1 = h.worker.post_scroll_coalesced(scroll_ev(7, "100")).unwrap();
    let s2 = h.worker.post_scroll_coalesced(scroll_ev(7, "200")).unwrap();
    assert_eq!(s1, s2, "contiguous tail scrolls must coalesce in place");

    // An intervening Press breaks contiguity: the next scroll for node 7 must NOT merge across it.
    h.worker
        .post_reserving_slot(Event::Press { node: 5 })
        .unwrap();
    let s3 = h.worker.post_scroll_coalesced(scroll_ev(7, "300")).unwrap();
    assert_ne!(s3, s2, "must never coalesce across an intervening Press");

    let mut end = scroll_ev(7, "310");
    if let Event::Observed { record, .. } = &mut end {
        record.phase = Phase::Completed as u32;
    }
    let boundary = h.worker.post_scroll_coalesced(end).unwrap();
    let next = h.worker.post_scroll_coalesced(scroll_ev(7, "320")).unwrap();
    assert_ne!(s3, boundary);
    assert_ne!(boundary, next);

    // Settlement slot stays available even at the reserved capacity limit.
    h.worker.acknowledge(ack(1)).unwrap();

    h.release.send(()).unwrap();
    barrier(&h.worker);
    let got: Vec<String> = h.log.try_iter().collect();
    assert_eq!(got.len(), 7);
    assert!(
        got[1].contains("[50, 48, 48]"),
        "expected coalesced 200: {}",
        got[1]
    );
    assert!(
        got[2].contains("Press { node: 5 }"),
        "expected Press in order: {}",
        got[2]
    );
    assert!(
        got[3].contains("[51, 48, 48]"),
        "expected post-Press 300: {}",
        got[3]
    );
    assert!(got[4].contains("[51, 49, 48]"));
    assert!(got[5].contains("[51, 50, 48]"));
    assert_eq!(got[6], "ack 1");
}

#[test]
fn scroll_coalesce_preserves_completion_order_under_pressure() {
    let h = harness(3, true, Seed::None);
    let scroll = |completed| {
        let (record, value) =
            scroll_observation(1, 1, exact_scene::Target::new(1, 7, 1), 60., 90., completed);
        Event::Observed { record, value }
    };
    h.worker.post(Event::Press { node: 99 }).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    h.worker
        .post_reserving_slot(Event::Press { node: 5 })
        .unwrap();
    h.worker.post_scroll_coalesced(scroll(true)).unwrap();
    assert_eq!(
        h.worker.post_scroll_coalesced(scroll(false)),
        Err(Verdict::QueueFull)
    );
    h.release.send(()).unwrap();
    barrier(&h.worker);
    h.worker
        .post_reserving_slot(Event::Press { node: 6 })
        .unwrap();
    h.worker.acknowledge(ack(1)).unwrap();
    barrier(&h.worker);
    let log: Vec<_> = h.log.try_iter().collect();
    assert_eq!(log.len(), 5, "{log:?}");
    assert!(log[2].contains(&format!("{:?}", b"60/90")), "{log:?}");
    assert!(log[3].contains("Press { node: 6 }"), "{log:?}");
    assert_eq!(log[4], "ack 1");
}

#[test]
fn scroll_coalesce_bounds_the_completion_reserve_and_keeps_room_to_acknowledge() {
    let h = harness(3, true, Seed::None);
    let end = || {
        let (record, value) =
            scroll_observation(1, 1, exact_scene::Target::new(1, 7, 1), 60., 90., true);
        Event::Observed { record, value }
    };
    h.worker.post(Event::Press { node: 99 }).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    h.worker
        .post_reserving_slot(Event::Press { node: 5 })
        .unwrap();
    for _ in 0..3 {
        h.worker.post_scroll_coalesced(end()).unwrap();
    }
    assert_eq!(
        h.worker.post_scroll_coalesced(end()),
        Err(Verdict::QueueFull)
    );
    h.worker.acknowledge(ack(1)).unwrap();
    h.release.send(()).unwrap();
    barrier(&h.worker);
    let log: Vec<_> = h.log.try_iter().collect();
    assert_eq!(log.len(), 6, "{log:?}");
    assert_eq!(log[5], "ack 1");
}

#[test]
fn scroll_backpressure_wakes_after_a_quiet_turn() {
    let h = harness(3, true, Seed::None);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    h.worker
        .post_reserving_slot(Event::Press { node: 5 })
        .unwrap();
    let motion = || {
        let (record, value) =
            scroll_observation(1, 1, exact_scene::Target::new(1, 7, 1), 60., 90., false);
        Event::Observed { record, value }
    };
    let refused = h.worker.post_scroll_or_wake(motion());
    let acked = h.worker.acknowledge(ack(7));
    h.release.send(()).unwrap();
    assert_eq!(refused, Err(Verdict::QueueFull));
    assert!(acked.is_ok());
    barrier(&h.worker);
    assert_eq!(h.wakes.try_iter().count(), 1, "missing retry wake");
    assert!(h.worker.drain().revision.unwrap().is_none());
    h.worker.post_scroll_coalesced(motion()).unwrap();
    barrier(&h.worker);
    let log: Vec<_> = h.log.try_iter().collect();
    assert_eq!(log.len(), 4, "{log:?}");
    assert_eq!(log[2], "ack 7");
    assert!(log[3].contains(&format!("{:?}", b"60/90")));
    assert!(h.wakes.try_recv().is_err());

    // A queue with only a settlement slot can never accept this motion.
    let small = harness(1, false, Seed::None);
    assert_eq!(
        small.worker.post_scroll_or_wake(motion()),
        Err(Verdict::QueueFull)
    );
    assert!(
        small.worker.is_settled(),
        "waiting forever for an input slot"
    );
}

#[test]
fn reply_backpressure_preserves_order_and_wakes_without_a_revision() {
    let h = harness(4, true, Seed::None);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let mut pending = (1..=4)
        .map(|i| (i, Reply::Called(Ok(vec![i as u8]))))
        .collect();
    let result = h.worker.deliver_pending(&mut pending);
    let settlement = h.worker.acknowledge(ack(7));
    h.release.send(()).unwrap();
    assert_eq!(result, Ok(()));
    assert!(settlement.is_ok());
    assert_eq!(pending.len(), 2);
    assert_eq!(pending.front(), Some(&(3, Reply::Called(Ok(vec![3])))));
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    barrier(&h.worker);
    assert!(h.worker.drain().revision.unwrap().is_none());
    h.worker.deliver_pending(&mut pending).unwrap();
    assert!(pending.is_empty());
    barrier(&h.worker);
    assert_eq!(
        h.log.try_iter().collect::<Vec<_>>(),
        [
            "Back",
            "deliver 1",
            "deliver 2",
            "ack 7",
            "deliver 3",
            "deliver 4"
        ]
    );
}

#[test]
fn owner_backpressure_wakes_for_the_final_clear_without_a_revision() {
    let h = harness(3, true, Seed::None);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let id = ContentOwnerId {
        node: 9,
        generation: 4,
    };
    let mut sample = OwnerSample {
        width: 438.,
        height: 312.,
        ..Default::default()
    };
    sample.safe_area.top = 22.;
    h.worker.update_owner(id, Some(sample)).unwrap();
    assert_eq!(h.worker.update_owner(id, None), Err(Verdict::QueueFull));
    assert_eq!(
        h.worker.attach_inspector(12, id, true),
        Err(Verdict::QueueFull)
    );
    let acked = h.worker.acknowledge(ack(7));
    h.release.send(()).unwrap();
    assert!(acked.is_ok());
    barrier(&h.worker);
    assert_eq!(h.wakes.try_iter().count(), 1);
    assert!(h.worker.drain().revision.unwrap().is_none());
    let mut geometry = SheetGeometry::default();
    geometry.presenter_safe.top = 19.;
    h.worker.attach_inspector(12, id, true).unwrap();
    barrier(&h.worker);
    let mut frames = WindowFrames::default();
    frames.content_safe.top = 8.;
    h.worker
        .update_column(id, sample, geometry, frames)
        .unwrap();
    barrier(&h.worker);
    h.worker.attach_inspector(12, id, false).unwrap();
    barrier(&h.worker);
    h.worker.update_sheet(id, sample, geometry).unwrap();
    barrier(&h.worker);
    h.worker
        .update_scroll_geometry(
            10,
            id,
            Some(ScrollMeasurement {
                adjusted: SafeAreaInsets {
                    left: -2.5,
                    ..Default::default()
                },
                frame: SegmentRect::new(1., -4.5, 100., 200.),
                content: SegmentRect::new(0., 0., 100., 432.25),
            }),
        )
        .unwrap();
    barrier(&h.worker);
    h.worker.update_scroll_geometry(11, id, None).unwrap();
    barrier(&h.worker);
    h.worker.update_owner(id, None).unwrap();
    barrier(&h.worker);
    assert_eq!(
        h.log.try_iter().collect::<Vec<_>>(),
        [
            "Back",
            "owner 9 4 Some(22.0)",
            "ack 7",
            "inspector 12 9 4 true",
            "column 9 4 22 19 8",
            "inspector 12 9 4 false",
            "sheet 9 4 22 19",
            "scroll 10 9 4 Some((-2.5, -4.5, 432.25))",
            "scroll 11 9 4 None",
            "owner 9 4 None"
        ]
    );
}

#[cfg(exact_native)]
fn moved(node: u32, x: u32) -> Event {
    Event::Shown {
        revision: 4,
        generation: 1,
        input: Box::new(Event::Native {
            target: exact_scene::Target::new(4, node, 1),
            kind: exact_scene::NativeEvent::PointerMove,
            request: 0,
            value: x.to_string(),
        }),
    }
}

#[cfg(exact_native)]
#[test]
fn pointer_moves_replace_only_a_queued_move_for_the_same_node() {
    let h = harness(6, true, Seed::None);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    // More moves than the queue holds keep one slot and the newest position.
    let (first, _) = h.worker.post_pointer_coalesced(moved(7, 0)).unwrap();
    for x in 1..128 {
        let posted = h.worker.post_pointer_coalesced(moved(7, x));
        assert_eq!(posted, Ok((first, true)));
    }
    let press = Event::Shown {
        revision: 4,
        generation: 1,
        input: Box::new(Event::Press { node: 7 }),
    };
    let (pressed, _) = h.worker.post_pointer_coalesced(press.clone()).unwrap();
    let after = h.worker.post_pointer_coalesced(moved(7, 128)).unwrap();
    let other = h.worker.post_pointer_coalesced(moved(8, 129)).unwrap();
    assert!(first < pressed && pressed < after.0 && after.0 < other.0);
    assert!(
        !after.1 && !other.1,
        "a move passed a press or another node"
    );
    // Presses never replace, so a full queue still refuses one.
    let full = h.worker.post_pointer_coalesced(press.clone());
    assert_eq!(full, Err(Verdict::QueueFull));
    h.release.send(()).unwrap();
    barrier(&h.worker);
    let order = [moved(7, 127), press, moved(7, 128), moved(8, 129)];
    let mut expected = vec!["Back".to_string()];
    expected.extend(order.iter().map(|e| format!("{e:?}")));
    assert_eq!(h.log.try_iter().collect::<Vec<_>>(), expected);
}

#[cfg(exact_host_appkit)]
#[path = "scroll_publish_tests.rs"]
mod scroll_publish_tests;
