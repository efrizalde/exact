use super::*;

#[test]
fn appkit_scroll_publishes_past_queued_observers_and_deliveries() {
    let h = harness(12, true, Seed::None);
    let first = h.worker.post_scroll_or_wake(motion(1, 4, 120.)).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let owner = ContentOwnerId {
        node: 9,
        generation: 4,
    };
    h.worker.deliver(1, reply()).unwrap();
    h.worker.update_scroll_geometry(10, owner, None).unwrap();
    #[cfg(exact_native)]
    {
        let target = exact_scene::Target::new(4, 7, 1);
        let (record, value) = placement_observation(1, 1, target, [1, 1, 1], 0., 120., false);
        h.worker.post(Event::Observed { record, value }).unwrap();
        h.worker.post_pointer_coalesced(moved(7, 10)).unwrap();
    }
    let second = h.worker.post_scroll_or_wake(motion(1, 4, 240.)).unwrap();
    for value in [1u8, 2] {
        h.sibling
            .send(Revision {
                utf8: vec![value],
                ..Revision::default()
            })
            .unwrap();
    }
    h.release.send(()).unwrap();
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    let mid = h.worker.drain();
    assert_eq!(mid.revision_through, first);
    assert_eq!(mid.revision.unwrap().unwrap().utf8, [1]);
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    let tail = h.worker.drain();
    assert!(tail.revision_through >= first && tail.revision_through <= second);
    assert_eq!(tail.revision.unwrap().unwrap().utf8, [2]);
    barrier(&h.worker);
}

#[test]
fn appkit_scroll_completion_publishes_past_queued_observers_and_deliveries() {
    let h = harness(12, true, Seed::None);
    let target = exact_scene::Target::new(4, 7, 1);
    let (record, value) = scroll_observation(1, 1, target, 40., 900., true);
    let done = h
        .worker
        .post_scroll_or_wake(Event::Observed { record, value })
        .unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let owner = ContentOwnerId {
        node: 9,
        generation: 4,
    };
    h.worker.deliver(2, reply()).unwrap();
    h.worker.update_scroll_geometry(11, owner, None).unwrap();
    #[cfg(exact_native)]
    h.worker.post_pointer_coalesced(moved(7, 20)).unwrap();
    h.sibling
        .send(Revision {
            utf8: vec![7],
            ..Revision::default()
        })
        .unwrap();
    h.release.send(()).unwrap();
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    let settled = h.worker.drain();
    assert_eq!(settled.revision_through, done);
    assert_eq!(settled.revision.unwrap().unwrap().utf8, [7]);
    barrier(&h.worker);
}

#[test]
fn appkit_acknowledge_mid_scroll_publishes_deferred_refill_without_starvation() {
    deferred_refill(false);
}

#[test]
fn appkit_acknowledgement_after_scroll_completion_releases_the_last_refill() {
    deferred_refill(true);
}

fn deferred_refill(completed: bool) {
    struct RefillEngine {
        dirty: u8,
        published: u8,
        in_flight: bool,
        dirty2: mpsc::Sender<()>,
        ack_entered: mpsc::Sender<()>,
        ack_release: Receiver<()>,
    }
    impl Engine for RefillEngine {
        type Capability = u64;
        fn info(_: &u64) -> CapabilityInfo {
            panic!("no work")
        }
        fn post(&mut self, _: Event) -> Verdict {
            self.dirty += 1;
            Verdict::Queued
        }
        fn run(&mut self) -> Verdict {
            if self.dirty == 2 {
                let _ = self.dirty2.send(());
            }
            Verdict::Accepted
        }
        fn sync(&mut self, _: Question) -> Result<Answered, Verdict> {
            Ok(Answered::Texts(vec![]))
        }
        fn deliver(&mut self, _: &u64, _: Reply) -> Verdict {
            Verdict::Accepted
        }
        fn resize(&mut self, _: Viewport) -> Verdict {
            Verdict::Accepted
        }
        fn acknowledge(&mut self, _: Acknowledgement) -> Verdict {
            self.in_flight = false;
            self.ack_entered.send(()).unwrap();
            self.ack_release.recv().unwrap();
            Verdict::Accepted
        }
        fn refuse(&mut self, _: Acknowledgement) -> Verdict {
            Verdict::Accepted
        }
        fn open(&mut self, u: &str) -> Result<String, Refusal> {
            Ok(u.into())
        }
        fn take_revision(&mut self) -> Result<Option<Revision>, String> {
            if self.in_flight || self.published == self.dirty {
                return Ok(None);
            }
            self.in_flight = true;
            self.published = self.dirty;
            Ok(Some(Revision {
                utf8: vec![self.published],
                ..Revision::default()
            }))
        }
        fn take_work(&mut self) -> Vec<Work<u64>> {
            vec![]
        }
        fn take_cancelled(&mut self) -> Vec<Ticket> {
            vec![]
        }
        fn url(&self) -> String {
            "/".into()
        }
        fn turns(&self, _: u64) -> Vec<Turn> {
            vec![]
        }
    }
    let (wake, wakes) = channel();
    let (d2_tx, d2_rx) = channel();
    let (ack_tx, ack_entered) = channel();
    let (release_ack, wait_ack) = channel();
    let worker = Worker::start(
        12,
        move || RefillEngine {
            dirty: 0,
            published: 0,
            in_flight: false,
            dirty2: d2_tx,
            ack_entered: ack_tx,
            ack_release: wait_ack,
        },
        move || {
            let _ = wake.send(());
        },
    )
    .unwrap();
    let seq1 = worker.post_scroll_or_wake(motion(1, 4, 100.)).unwrap();
    wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    let rev1 = worker.drain();
    assert_eq!(rev1.revision_through, seq1);
    assert_eq!(rev1.revision.unwrap().unwrap().utf8, [1]);

    // While rev 1 is still in flight, seq 2 mutates the list (deferred refill).
    let target = exact_scene::Target::new(4, 7, 1);
    let (record, value) = scroll_observation(1, 1, target, 200., 900., completed);
    let seq2 = worker
        .post_scroll_or_wake(Event::Observed { record, value })
        .unwrap();
    d2_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    // When rev 1 is acknowledged while more scroll motion and deliveries are queued,
    // publish() must emit seq 2's refill immediately instead of starving until idle.
    let ack_seq = worker.acknowledge(ack(1)).unwrap();
    ack_entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let _ = wakes.try_iter().count();
    if !completed {
        worker.post_scroll_or_wake(motion(1, 4, 300.)).unwrap();
    }
    let delivery = worker.deliver(3, reply()).unwrap();
    release_ack.send(()).unwrap();

    wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    let rev2 = worker.drain();
    assert!(seq2 < ack_seq && ack_seq < delivery);
    assert_eq!(rev2.revision_through, ack_seq);
    assert_eq!(rev2.revision.unwrap().unwrap().utf8, [2]);
    drop(worker);
}
