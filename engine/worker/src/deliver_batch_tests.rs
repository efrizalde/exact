//! Regression tests for batched `Deliver` draining, FIFO barriers, shutdown safety,
//! and preserving LLP 1250.001 D2 motion admission order.
use super::*;
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{Acknowledgement, Metrics, StyledPlatform};
use exact_scene::{Snapshot, Target};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct FixedMeasure;
impl StyledPlatform for FixedMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs[0].style.font_size;
        let advance = size / 2.;
        let wrap = ((width / advance).floor() as usize).max(1);
        let (mut widest, mut lines) = (0, 0);
        for line in text.split('\n') {
            let n = line.chars().count();
            widest = widest.max(n.min(wrap));
            lines += n.max(1).div_ceil(wrap);
        }
        Metrics::new(
            (advance * widest as f32).min(width),
            size * lines as f32,
            size - size / 4.,
        )
    }
}

fn make_core(source: &str, id: u64) -> CoreEngine {
    let plan = contract::compile(source).expect("compile plan");
    let host = HostInputs {
        viewport: Viewport {
            width: 960.0,
            height: 720.0,
            font: 15.0,
        },
        platform: Box::new(FixedMeasure),
        column: exact_kernel_style::style::metrics::Column::Web,
    };
    CoreEngine::new(&plan, id, host).expect("core engine")
}

/// Generates a multi-section Contract source with `count` async resources,
/// one failing resource (index 10), and one follow-up resource gated on index 5.
fn multi_section_source(count: usize) -> String {
    let mut src = String::from(
        "type Section = { title: string, detail: string, count: number }\n\
         type Follow = { note: string }\n",
    );
    for i in 0..count {
        src.push_str(&format!(
            "source fetch{i}() -> Section:\n  url \"https://api.example/section/{i}\"\n"
        ));
    }
    src.push_str(
        "source fetchFollow(tag: string) -> Follow:\n  url \"https://api.example/follow/{tag}\"\n\
         component App:\n  state captured = \"\"\n",
    );
    for i in 0..count {
        src.push_str(&format!(
            "  resource s{i} = fetch{i}() as shape Section else empty()\n"
        ));
    }
    src.push_str(
        "  resource follow = fetchFollow(s5.title) when s5.count > 0 as shape Follow else empty()\n\
         \x20 action capture:\n\
         \x20   captured = `${s0.count}:${s11.count}:${s12.count}:${s24.count}`\n\
         \x20 view:\n\
         \x20   scroll width=\"100%\" height=720:\n\
         \x20     column padding=12 gap=8:\n\
         \x20       button \"Capture\" press=capture testId=\"capture\"\n\
         \x20       text `captured:${captured}` testId=\"captured\"\n\
         \x20       text `follow:${follow.note}` testId=\"follow\"\n",
    );
    for i in 0..count {
        src.push_str(&format!(
            "        column padding=8 gap=4:\n\
             \x20         text `${{s{i}.title}} (#${{s{i}.count}})`\n\
             \x20         text s{i}.detail\n\
             \x20         text (failed(s{i}) ? `err:{i}` : \"ok\")\n"
        ));
    }
    src
}

fn section_reply(i: usize) -> Reply {
    if i == 10 {
        Reply::Failed {
            kind: FailureKind::Network,
            message: "offline-10".into(),
        }
    } else {
        Reply::Response {
            status: 200,
            headers: vec![],
            body: format!(
                r#"{{"title":"Section {i}","detail":"Loaded row details for card {i}","count":{}}}"#,
                i + 1
            )
            .into_bytes(),
        }
    }
}

struct CountingCore {
    inner: CoreEngine,
    projections: Arc<Mutex<Vec<usize>>>,
    deliveries: Arc<AtomicUsize>,
    after_turns: Arc<AtomicBool>,
    gate_enter: Option<mpsc::Sender<()>>,
    gate_release: Option<Receiver<()>>,
}

impl Engine for CountingCore {
    type Capability = <CoreEngine as Engine>::Capability;
    fn info(c: &Self::Capability) -> CapabilityInfo {
        <CoreEngine as Engine>::info(c)
    }
    fn post(&mut self, event: Event) -> Verdict {
        self.inner.post(event)
    }
    fn run(&mut self) -> Verdict {
        if let Some(enter) = self.gate_enter.take() {
            let _ = enter.send(());
            if let Some(release) = self.gate_release.take() {
                let _ = release.recv();
            }
        }
        self.inner.run()
    }
    fn sync(&mut self, q: Question) -> Result<Answered, Verdict> {
        self.inner.sync(q)
    }
    fn deliver(&mut self, c: &Self::Capability, r: Reply) -> Verdict {
        self.deliveries.fetch_add(1, Ordering::SeqCst);
        self.inner.deliver(c, r)
    }
    fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
        self.inner.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.inner.take_cancelled()
    }
    fn resize(&mut self, v: Viewport) -> Verdict {
        self.inner.resize(v)
    }
    fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        self.inner.acknowledge(a)
    }
    fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        self.inner.refuse(a)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        let rev = self.inner.take_revision()?;
        if rev.is_some() {
            let count = self.deliveries.load(Ordering::SeqCst);
            if count > 0 {
                self.projections.lock().unwrap().push(count);
            }
        }
        Ok(rev)
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.inner.open(url)
    }
    fn url(&self) -> String {
        self.inner.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.after_turns.store(true, Ordering::SeqCst);
        self.inner.turns(from)
    }
}

fn receipt(rev: &Revision) -> Acknowledgement {
    let h = &rev.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

#[test]
fn burst_of_26_queued_deliveries_hands_over_once_after_reply_26_and_matches_serial_scene() {
    let count = 26;
    let plan = multi_section_source(count);

    // Reference: serial delivery directly into CoreEngine.
    let mut reference = make_core(&plan, 42);
    reference.open("/").unwrap();
    let ref_init = reference.take_revision().unwrap().unwrap();
    let mut ref_snap = Snapshot::default();
    ref_snap.apply(&ref_init).unwrap();
    reference.acknowledge(receipt(&ref_init));
    let ref_work = reference.take_work();
    assert_eq!(ref_work.len(), count);
    let mut ref_followups = Vec::new();
    for (i, w) in ref_work.iter().enumerate() {
        assert_eq!(
            reference.deliver(&w.capability, section_reply(i)),
            Verdict::Accepted
        );
        ref_followups.extend(reference.take_work());
    }
    let ref_final = reference.take_revision().unwrap().unwrap();
    ref_snap.apply(&ref_final).unwrap();
    assert_eq!(ref_followups.len(), 1, "expected 1 follow-up request");

    // Batched worker delivery after an active scroll so AppKit's continuous path is covered too.
    let projections = Arc::new(Mutex::new(Vec::new()));
    let handovers = Arc::new(Mutex::new(Vec::new()));
    let deliveries = Arc::new(AtomicUsize::new(0));
    let after_turns = Arc::new(AtomicBool::new(false));
    let (enter_tx, enter_rx) = channel();
    let (release_tx, release_rx) = channel();
    let (wake_tx, wake_rx) = channel();
    let plan_w = plan.clone();
    let proj_w = projections.clone();
    let deliv_w = deliveries.clone();
    let after_w = after_turns.clone();
    let hand_w = handovers.clone();
    let worker = Worker::start_with_host(
        64,
        move |_| {
            let mut inner = make_core(&plan_w, 42);
            inner.open("/").unwrap();
            CountingCore {
                inner,
                projections: proj_w,
                deliveries: deliv_w,
                after_turns: after_w,
                gate_enter: Some(enter_tx),
                gate_release: Some(release_rx),
            }
        },
        move || {
            let _ = wake_tx.send(());
        },
        None,
        move |core| {
            if !core.after_turns.load(Ordering::SeqCst) {
                let seen = core.deliveries.load(Ordering::SeqCst);
                if seen > 0 {
                    hand_w.lock().unwrap().push(seen);
                }
            }
            false
        },
    )
    .unwrap();

    wake_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let boot = worker.drain();
    let init_rev = boot.revision.unwrap().unwrap();
    let mut worker_snap = Snapshot::default();
    worker_snap.apply(&init_rev).unwrap();
    let initial_work = boot.work;
    assert_eq!(initial_work.len(), count);
    worker.acknowledge(receipt(&init_rev)).unwrap();
    worker.turns(0).unwrap();

    let scroll_node = init_rev
        .nodes
        .iter()
        .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
        .unwrap();
    let scroll_target = Target::new(
        init_rev.header.revision,
        scroll_node.node,
        scroll_node.generation,
    );
    let (rec, val) = scroll_observation(
        init_rev.header.session,
        init_rev.header.generation,
        scroll_target,
        10.0,
        400.0,
        false,
    );
    worker
        .post_scroll_or_wake(Event::Observed {
            record: rec,
            value: val,
        })
        .unwrap();
    enter_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let _ = worker.drain();
    while wake_rx.try_recv().is_ok() {}
    projections.lock().unwrap().clear();
    handovers.lock().unwrap().clear();
    deliveries.store(0, Ordering::SeqCst);
    after_turns.store(false, Ordering::SeqCst);

    let mut pending: VecDeque<_> = initial_work
        .into_iter()
        .enumerate()
        .map(|(i, w)| (w.capability, section_reply(i)))
        .collect();
    worker.deliver_pending(&mut pending).unwrap();
    assert!(
        pending.is_empty(),
        "all 26 replies must fit in the worker queue"
    );

    release_tx.send(()).unwrap();
    worker.turns(0).unwrap();

    let drained = worker.drain();
    let verdict_count = drained
        .notifications
        .iter()
        .filter(|n| {
            matches!(
                n,
                Notification::Verdict {
                    verdict: Verdict::Accepted,
                    ..
                }
            )
        })
        .count();
    let rev = drained
        .revision
        .unwrap()
        .expect("batched deliveries must publish a revision");
    worker_snap.apply(&rev).unwrap();

    assert_eq!(deliveries.load(Ordering::SeqCst), count);
    assert_eq!(
        *handovers.lock().unwrap(),
        vec![count],
        "first handover with 26 ready replies must happen once after reply 26, not after reply 1"
    );
    assert_eq!(
        *projections.lock().unwrap(),
        vec![count],
        "26 ready replies must trigger one projection after reply 26"
    );
    assert_eq!(
        verdict_count,
        count + 1,
        "all 26 delivery verdicts + scroll verdict"
    );
    assert_eq!(
        drained.work.len(),
        1,
        "follow-up request from reply #5 must be preserved"
    );
    assert_eq!(drained.work[0].url, ref_followups[0].url);
    assert_eq!(
        worker_snap.tables(),
        ref_snap.tables(),
        "batched delivery scene tables must be bit-identical to serial delivery"
    );
}

#[test]
fn fifo_barrier_preserves_order_when_press_sits_between_deliveries() {
    let count = 25;
    let plan = multi_section_source(count);
    let projections = Arc::new(Mutex::new(Vec::new()));
    let handovers = Arc::new(Mutex::new(Vec::new()));
    let deliveries = Arc::new(AtomicUsize::new(0));
    let after_turns = Arc::new(AtomicBool::new(false));
    let (enter_tx, enter_rx) = channel();
    let (release_tx, release_rx) = channel();
    let (wake_tx, wake_rx) = channel();
    let plan_w = plan.clone();
    let proj_w = projections.clone();
    let deliv_w = deliveries.clone();
    let after_w = after_turns.clone();
    let hand_w = handovers.clone();
    let worker = Worker::start_with_host(
        64,
        move |_| {
            let mut inner = make_core(&plan_w, 44);
            inner.open("/").unwrap();
            CountingCore {
                inner,
                projections: proj_w,
                deliveries: deliv_w,
                after_turns: after_w,
                gate_enter: Some(enter_tx),
                gate_release: Some(release_rx),
            }
        },
        move || {
            let _ = wake_tx.send(());
        },
        None,
        move |core| {
            if !core.after_turns.load(Ordering::SeqCst) {
                let seen = core.deliveries.load(Ordering::SeqCst);
                if seen > 0 {
                    hand_w.lock().unwrap().push(seen);
                }
            }
            false
        },
    )
    .unwrap();

    wake_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let boot = worker.drain();
    let init_rev = boot.revision.unwrap().unwrap();
    let initial_work = boot.work;
    assert_eq!(initial_work.len(), count);
    let button = init_rev
        .nodes
        .iter()
        .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
        .expect("capture button")
        .node;
    worker.acknowledge(receipt(&init_rev)).unwrap();
    worker.turns(0).unwrap();

    worker.post(Event::Back).unwrap();
    enter_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    handovers.lock().unwrap().clear();
    after_turns.store(false, Ordering::SeqCst);

    for i in 0..12 {
        worker
            .deliver(initial_work[i].capability.clone(), section_reply(i))
            .unwrap();
    }
    worker.post(Event::Press { node: button }).unwrap();
    for i in 12..count {
        worker
            .deliver(initial_work[i].capability.clone(), section_reply(i))
            .unwrap();
    }

    release_tx.send(()).unwrap();
    worker.turns(0).unwrap();
    let rev = worker.drain().revision.unwrap().expect("final revision");
    let mut snap = Snapshot::default();
    snap.apply(&init_rev).unwrap();
    snap.apply(&rev).unwrap();

    let texts: Vec<String> = snap
        .all_reading_order()
        .into_iter()
        .filter_map(|id| snap.row::<exact_scene::Text>(id).map(|(_, s)| s.clone()))
        .collect();
    assert!(
        texts.iter().any(|t| t == "captured:1:12:0:0"),
        "Press must run strictly after deliveries 0..12 and before 12..25, got texts: {:?}",
        &texts[..texts.len().min(6)]
    );
    assert!(
        texts.iter().any(|t| t == "Section 24 (#25)"),
        "deliveries after Press must also settle"
    );
    assert_eq!(
        *handovers.lock().unwrap(),
        vec![12, 12, count],
        "expected one handover per contiguous delivery batch plus the intervening Press"
    );
}

#[derive(Default)]
struct DeliveryProbe {
    frames: bool,
    ran: Arc<Mutex<Vec<u64>>>,
    back_entered: Option<mpsc::Sender<()>>,
    back_release: Option<Receiver<()>>,
    pause_on: Option<(u64, mpsc::Sender<()>, Receiver<()>)>,
    panic_on: Option<u64>,
    queued: Option<Event>,
}

impl Engine for DeliveryProbe {
    type Capability = u64;
    fn info(_: &u64) -> CapabilityInfo {
        panic!("no work")
    }
    fn post(&mut self, e: Event) -> Verdict {
        self.queued = Some(e);
        Verdict::Queued
    }
    fn run(&mut self) -> Verdict {
        if self.queued.take().is_none() {
            return Verdict::Idle;
        }
        if let Some(entered) = self.back_entered.take() {
            entered.send(()).unwrap();
            if let Some(release) = self.back_release.take() {
                release.recv_timeout(Duration::from_secs(2)).unwrap();
            }
        }
        Verdict::Accepted
    }
    fn sync(&mut self, _: Question) -> Result<Answered, Verdict> {
        Ok(Answered::Texts(vec![]))
    }
    fn deliver(&mut self, cap: &u64, _: Reply) -> Verdict {
        self.ran.lock().unwrap().push(*cap);
        if self.panic_on == Some(*cap) {
            panic!("seeded delivery panic on reply {cap}");
        }
        if self.pause_on.as_ref().is_some_and(|(id, _, _)| id == cap) {
            let (_, entered, release) = self.pause_on.take().unwrap();
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        Verdict::Accepted
    }
    fn take_work(&mut self) -> Vec<Work<u64>> {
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
        let count = self.ran.lock().unwrap().len();
        Ok((self.frames && count > 0).then(|| Revision {
            utf8: vec![count as u8],
            ..Revision::default()
        }))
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
}

#[cfg(exact_host_appkit)]
#[test]
fn scrolling_can_publish_at_the_delivery_limit_with_more_replies_waiting() {
    let (entered, first) = channel();
    let (release, resume) = channel();
    let (wake, wakes) = channel();
    let worker = Worker::start(
        2,
        move || DeliveryProbe {
            frames: true,
            pause_on: Some((1, entered, resume)),
            ..DeliveryProbe::default()
        },
        move || {
            let _ = wake.send(());
        },
    )
    .unwrap();
    worker.post_scroll_or_wake(motion(1, 4, 120.)).unwrap();
    worker.deliver(1, reply()).unwrap();
    first.recv_timeout(Duration::from_secs(5)).unwrap();
    let second = worker.deliver(2, reply()).unwrap();
    let third = worker.deliver(3, reply()).unwrap();
    release.send(()).unwrap();

    for (sequence, count) in [(second, 2), (third, 3)] {
        wakes.recv_timeout(Duration::from_secs(5)).unwrap();
        let frame = worker.drain();
        assert_eq!(frame.revision_through, sequence);
        assert_eq!(frame.revision.unwrap().unwrap().utf8, [count]);
    }
}

fn collect_until_stopped(mailbox: &Mailbox<u64>, wakes: &Receiver<()>) -> Vec<Notification> {
    let mut notes = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        notes.extend(mailbox.drain().notifications);
        if notes
            .iter()
            .any(|n| matches!(n, Notification::Stopped { .. }))
        {
            return notes;
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .expect("timed out waiting for Stopped notification");
        wakes.recv_timeout(remaining).unwrap();
    }
}

#[test]
fn panic_during_publication_keeps_the_last_verdict_out_of_unrun() {
    let (wake, wakes) = channel();
    let worker = Worker::start_with_host(
        2,
        |_| DeliveryProbe::default(),
        move || {
            let _ = wake.send(());
        },
        None,
        |core| {
            if !core.ran.lock().unwrap().is_empty() {
                panic!("seeded failure after delivery");
            }
            false
        },
    )
    .unwrap();
    let seq = worker.deliver(1, reply()).unwrap();
    let notes = collect_until_stopped(&worker.mailbox(), &wakes);
    assert!(
        matches!(
            notes.as_slice(),
            [Notification::Verdict { sequence, verdict: Verdict::Accepted },
             Notification::Stopped { unrun, panicked: true }]
             if *sequence == seq && unrun.is_empty()
        ),
        "{notes:?}"
    );
}

#[test]
fn drop_during_first_batched_delivery_does_not_run_queued_replies() {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let ran_w = ran.clone();
    let (wake_tx, wakes) = channel();
    let (back_enter_tx, back_entered) = channel();
    let (back_release_tx, back_release) = channel();
    let (d1_enter_tx, d1_entered) = channel();
    let (d1_release_tx, d1_release) = channel();

    let worker = Worker::start(
        8,
        move || DeliveryProbe {
            ran: ran_w,
            back_entered: Some(back_enter_tx),
            back_release: Some(back_release),
            pause_on: Some((1, d1_enter_tx, d1_release)),
            ..DeliveryProbe::default()
        },
        move || {
            let _ = wake_tx.send(());
        },
    )
    .unwrap();
    worker.turns(0).unwrap();
    let _ = worker.drain();
    while wakes.try_recv().is_ok() {}

    // Queue all three deliveries together before the batch begins so eager draining would have taken 2 and 3.
    worker.post(Event::Back).unwrap();
    back_entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let s1 = worker.deliver(1, reply()).unwrap();
    let s2 = worker.deliver(2, reply()).unwrap();
    let s3 = worker.deliver(3, reply()).unwrap();
    let mailbox = worker.mailbox();

    back_release_tx.send(()).unwrap();
    d1_entered.recv_timeout(Duration::from_secs(2)).unwrap();

    // Drop the worker while reply 1 is still executing.
    drop(worker);
    d1_release_tx.send(()).unwrap();

    let notes = collect_until_stopped(&mailbox, &wakes);
    assert_eq!(
        *ran.lock().unwrap(),
        vec![1],
        "dropping the worker during reply 1 must not let replies 2 and 3 run"
    );
    assert!(
        notes.iter().any(|n| matches!(
            n,
            Notification::Verdict {
                sequence,
                verdict: Verdict::Accepted
            } if *sequence == s1
        )),
        "reply 1's accepted verdict must be preserved: {notes:?}"
    );
    assert!(
        !notes.iter().any(|n| matches!(
            n,
            Notification::Verdict { sequence, .. } if *sequence == s2 || *sequence == s3
        )),
        "unrun replies 2 and 3 must not emit verdicts: {notes:?}"
    );
    assert!(
        notes.iter().any(|n| matches!(
            n,
            Notification::Stopped { unrun, panicked: false } if *unrun == [s2, s3]
        )),
        "Stopped must report replies 2 and 3 as unrun without panic: {notes:?}"
    );
}

#[test]
fn panic_in_second_batched_delivery_preserves_first_accepted_verdict() {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let ran_w = ran.clone();
    let (wake_tx, wakes) = channel();
    let (back_enter_tx, back_entered) = channel();
    let (back_release_tx, back_release) = channel();

    let worker = Worker::start(
        8,
        move || DeliveryProbe {
            ran: ran_w,
            back_entered: Some(back_enter_tx),
            back_release: Some(back_release),
            panic_on: Some(2),
            ..DeliveryProbe::default()
        },
        move || {
            let _ = wake_tx.send(());
        },
    )
    .unwrap();
    worker.turns(0).unwrap();
    let _ = worker.drain();
    while wakes.try_recv().is_ok() {}

    // Queue all three deliveries together so they run as one batch; reply 2 panics.
    worker.post(Event::Back).unwrap();
    back_entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let s1 = worker.deliver(1, reply()).unwrap();
    let s2 = worker.deliver(2, reply()).unwrap();
    let s3 = worker.deliver(3, reply()).unwrap();
    let mailbox = worker.mailbox();

    back_release_tx.send(()).unwrap();
    let notes = collect_until_stopped(&mailbox, &wakes);

    assert_eq!(
        *ran.lock().unwrap(),
        vec![1, 2],
        "reply 1 must run, reply 2 must panic, and reply 3 must not run"
    );
    let accepted_pos = notes
        .iter()
        .position(|n| {
            matches!(
                n,
                Notification::Verdict {
                    sequence,
                    verdict: Verdict::Accepted
                } if *sequence == s1
            )
        })
        .unwrap_or_else(|| panic!("panic in reply 2 erased reply 1's accepted verdict: {notes:?}"));
    let stopped_pos = notes
        .iter()
        .position(|n| {
            matches!(
                n,
                Notification::Stopped { unrun, panicked: true } if *unrun == [s2, s3]
            )
        })
        .unwrap_or_else(|| {
            panic!("Stopped must report replies 2 and 3 as unrun with panicked=true: {notes:?}")
        });
    assert!(
        accepted_pos < stopped_pos,
        "reply 1's verdict must precede Stopped: {notes:?}"
    );
    assert_eq!(worker.deliver(4, reply()), Err(Verdict::Ended));
}

#[cfg(exact_native)]
#[test]
fn interleaved_hover_and_scroll_two_step_sequence_keeps_order() {
    use exact_scene::NativeEvent::{HoverEnter, HoverLeave};

    let hover = |node: u32, kind: exact_scene::NativeEvent| Event::Shown {
        revision: 4,
        generation: 1,
        input: Box::new(Event::Native {
            target: Target::new(4, node, 1),
            kind,
            request: 0,
            value: String::new(),
        }),
    };
    let press = Event::Shown {
        revision: 4,
        generation: 1,
        input: Box::new(Event::Press { node: 99 }),
    };

    let h = harness(16, true, Seed::None);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();

    let events = [
        hover(10, HoverLeave),
        hover(11, HoverEnter),
        motion(1, 4, 20.0),
        hover(11, HoverLeave),
        hover(12, HoverEnter),
        motion(1, 4, 40.0),
        press.clone(),
    ];
    let (_, r0) = h.worker.post_pointer_coalesced(events[0].clone()).unwrap();
    let (_, r1) = h.worker.post_pointer_coalesced(events[1].clone()).unwrap();
    let s20 = h.worker.post_scroll_or_wake(events[2].clone()).unwrap();
    let (_, r3) = h.worker.post_pointer_coalesced(events[3].clone()).unwrap();
    let (_, r4) = h.worker.post_pointer_coalesced(events[4].clone()).unwrap();
    let s40 = h.worker.post_scroll_or_wake(events[5].clone()).unwrap();
    let (_, r6) = h.worker.post_pointer_coalesced(events[6].clone()).unwrap();
    assert!(!r0 && !r1 && !r3 && !r4 && !r6);
    assert_ne!(
        s20, s40,
        "non-adjacent scroll observations must not coalesce across hover events"
    );

    h.release.send(()).unwrap();
    barrier(&h.worker);

    let mut expected = vec!["Back".to_string()];
    expected.extend(events.iter().map(|e| format!("{e:?}")));
    assert_eq!(
        h.log.try_iter().collect::<Vec<_>>(),
        expected,
        "all 4 hover events, 2 scrolls, and press must execute in exact FIFO order"
    );
}
