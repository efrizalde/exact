use super::*;

#[test]
fn malformed_range_cannot_replace_pending_worker_scroll() {
    held_scroll(false, false);
}

#[test]
fn a_full_scroll_queue_is_not_a_session_error() {
    held_scroll(true, false);
}

/// Nothing later replaces a placement answer or a gesture's epoch notice, so the
/// worker owes the host a wake when one fits again (LLP 1172.002.001 D2).
#[cfg(all(exact_host_appkit, exact_native))]
#[test]
fn a_refused_placement_answer_wakes_the_host_after_a_quiet_drain() {
    held_scroll(true, true);
}

fn held_scroll(fill_queue: bool, answer: bool) {
    let bytes = contract::compile(
        r#"component App
  state reading = ""
  action moved(x: number, y: number, e: ScrollEvent)
    reading = `${y}/${e.scrollHeight - e.clientHeight}`
  view
    column width="100%"
      scroll width="100%" height=100 scroll=moved
        column height=180 flex-shrink=0
      text reading
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let raw = grid_worker(&bytes, 7, 16.);
        let wake = attach_wake(raw);
        let first = wait_revision(raw, &wake);
        let node = first
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
            .unwrap();
        let session = &mut *raw.cast::<WorkerSession>();
        session.worker.as_ref().unwrap().turns(0).unwrap();

        // Hold the worker inside the resize wake, after it published the revision.
        // The next two reports must still be adjacent in its queue.
        let hold = wake.count.lock().unwrap();
        session
            .worker
            .as_ref()
            .unwrap()
            .resize(Viewport {
                width: 410.,
                height: 700.,
                font: 16.,
            })
            .unwrap();
        let resized = session.take_waiting_ms(5000).expect("resize");
        let h = resized.header;
        let target = Target::new(h.revision, node.node, node.generation);
        assert!(exact_worker_acknowledge(raw, &receipt(&resized)));
        let report = |offset, maximum| {
            exact_worker_scrolled(
                raw,
                h.session,
                h.generation,
                &target,
                offset,
                maximum,
                false,
            )
        };
        if fill_queue {
            let w = (*raw.cast::<WorkerSession>()).worker.as_ref().unwrap();
            // The acknowledgement occupies one slot, and settlement needs another.
            for _ in 2..WORKER_QUEUE_CAPACITY {
                w.resize(Viewport {
                    width: 410.,
                    height: 700.,
                    font: 16.,
                })
                .unwrap();
            }
            #[cfg(all(exact_host_appkit, exact_native))]
            let notice = || {
                exact_worker_placed(
                    raw,
                    h.session,
                    h.generation,
                    &target,
                    0,
                    1,
                    0,
                    0.,
                    45.,
                    false,
                )
            };
            #[cfg(not(all(exact_host_appkit, exact_native)))]
            let notice = || false;
            let before = *hold;
            let admitted = if answer { notice() } else { report(45., 90.) };
            let error = (*raw.cast::<WorkerSession>()).error.clone();
            drop(hold);
            let s = &mut *raw.cast::<WorkerSession>();
            s.worker.as_ref().unwrap().turns(0).unwrap();
            let wakes = *wake.count.lock().unwrap() - before;
            s.drain_mailbox();
            assert_eq!(admitted, !answer && !cfg!(exact_host_appkit));
            assert!(
                error.is_empty(),
                "transient pressure refused the window: {error}"
            );
            if cfg!(exact_host_appkit) {
                assert!(wakes >= 2, "missing wake after the held resize");
            }
            if answer {
                assert!(notice(), "the answer did not fit after the drain");
            } else if cfg!(exact_host_appkit) {
                assert!(report(60., 90.));
                let seen = wait_revision(raw, &wake);
                assert!(revision_texts(&seen).iter().any(|t| t == "60/90"));
            }
            exact_worker_free(raw);
            return;
        }
        let accepted = report(60., 90.);
        let invalid = [
            report(70., -1.),
            report(f64::NAN, 90.),
            report(70., f64::INFINITY),
        ];
        drop(hold);
        let session = &mut *raw.cast::<WorkerSession>();
        session.worker.as_ref().unwrap().turns(0).unwrap();
        let shown = session.drain_mailbox().map(|r| revision_texts(&r));
        let last = session.last_scroll_offset.get(&node.node).copied();
        exact_worker_free(raw);
        assert!(accepted);
        assert_eq!(invalid, [false; 3]);
        assert_eq!(last, (!cfg!(exact_host_appkit)).then_some(60.));
        assert!(shown.unwrap().iter().any(|s| s == "60/90"));
    }
}
