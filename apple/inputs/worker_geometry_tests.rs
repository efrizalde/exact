use super::*;

#[cfg(exact_host_appkit)]
#[test]
fn geometry_retries_the_second_listener_after_publication_between_posts() {
    use exact_scene::NativeEvent;
    let bytes = contract::compile(
        r#"component App:
  state count = 0
  state seen = 0
  action measure(w: number, h: number):
    count = count + 1
  action see(e: IntersectionObserverEntry):
    seen = seen + e.intersectionRatio
  action press:
    count = count + 1
  view:
    column:
      view resize=measure width=80 height=20
      view intersect=see width=80 height=20
      button "Press" press=press
      text `${count}:${seen}`
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let raw = grid_worker(&bytes, 12, 16.);
        let wake = attach_wake(raw);
        let first = wait_revision(raw, &wake);
        let post = |revision: u64, kind: NativeEvent, value: &str| {
            let site = first
                .sites
                .iter()
                .find(|s| match kind {
                    NativeEvent::Resize => s.resize != 0,
                    _ => s.intersect != 0,
                })
                .unwrap();
            let node = first.nodes.iter().find(|n| n.node == site.node).unwrap();
            let target = Target::new(revision, node.node, node.generation);
            let shown = (*raw.cast::<WorkerSession>()).shown().unwrap();
            let mut queued = false;
            let ok = mac::exact_worker_native(
                raw,
                &target,
                &shown,
                kind as u32,
                0,
                value.as_ptr(),
                value.len(),
                &mut queued,
            );
            assert_eq!(ok, queued);
            ok
        };
        let barrier = || {
            (*raw.cast::<WorkerSession>())
                .worker
                .as_ref()
                .unwrap()
                .turns(0)
                .unwrap()
        };
        barrier();
        assert!(post(first.header.revision, NativeEvent::Resize, ""));
        // The first barrier may itself postpone the take until its turn.
        barrier();
        barrier();
        let cached = post(first.header.revision, NativeEvent::Intersect, "1,1");
        let second = wait_revision(raw, &wake);
        assert!(revision_texts(&second).contains(&"1:0".into()));
        assert!(!cached, "an unread revision invalidates the second reading");
        barrier();
        // Hold the wake after resize. The acknowledgement and identical
        // viewport updates fill the queue without changing the new mount.
        let hold = wake.count.lock().unwrap();
        let viewport = Viewport {
            width: 410.,
            height: 700.,
            font: 16.,
        };
        let session = &mut *raw.cast::<WorkerSession>();
        session.worker.as_ref().unwrap().resize(viewport).unwrap();
        let resized = session.take_waiting_ms(5000).expect("resize");
        assert!(exact_worker_acknowledge(raw, &receipt(&resized)));
        let worker = (*raw.cast::<WorkerSession>()).worker.as_ref().unwrap();
        for _ in 2..WORKER_QUEUE_CAPACITY {
            worker.resize(viewport).unwrap();
        }
        let crossing = || post(resized.header.revision, NativeEvent::Intersect, "1,1");
        let node = first
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
            .unwrap();
        let target = Target::new(resized.header.revision, node.node, node.generation);
        let shown = (*raw.cast::<WorkerSession>()).shown().unwrap();
        let deferred = !crossing();
        let mut queued = false;
        let pressed = exact_worker_press(raw, &target, &shown, &mut queued);
        let retry_blocked = !crossing();
        let prior = take_worker_error(raw);
        let still_blocked = !crossing();
        let current = take_worker_error(raw);
        drop(hold);
        assert!(deferred && !pressed && !queued && retry_blocked && still_blocked);
        assert_eq!(prior, "worker input QueueFull");
        assert!(current.is_empty(), "{current}");
        barrier();
        assert!(crossing());
        let third = wait_revision(raw, &wake);
        assert!(revision_texts(&third).contains(&"1:1".into()));
        barrier();
        assert!(exact_worker_take(raw).is_null());
        exact_worker_free(raw);
    }
}

#[test]
fn a_full_queue_defers_geometry_observations_but_refuses_other_input() {
    let bytes = contract::compile("component App:\n  view:\n    text \"Hello\" width=\"100%\"\n")
        .unwrap()
        .encode();
    unsafe {
        let raw = grid_worker(&bytes, 11, 16.);
        let wake = attach_wake(raw);
        let first = wait_revision(raw, &wake);
        let node = &first.nodes[0];
        let target = Target::new(first.header.revision, node.node, node.generation);
        let identity = *exact_worker_shown_identity(raw);
        let session = &mut *raw.cast::<WorkerSession>();
        session.worker.as_ref().unwrap().turns(0).unwrap();
        // Stall the worker in the wake that follows this resize, so input accumulates.
        let hold = wake.count.lock().unwrap();
        let viewport = Viewport {
            width: 410.,
            height: 700.,
            font: 16.,
        };
        session.worker.as_ref().unwrap().resize(viewport).unwrap();
        session.take_waiting_ms(5000).expect("resize publication");
        let observe = |kind| Event::Native {
            target,
            kind,
            request: 0,
            value: String::new(),
        };
        let mut deferred = Vec::new();
        for kind in [
            exact_scene::NativeEvent::Resize,
            exact_scene::NativeEvent::Intersect,
        ] {
            let mut admitted = 0;
            while session.queue_input(target, identity, observe(kind), ptr::null_mut()) {
                admitted += 1;
                assert!(admitted <= 2 * WORKER_QUEUE_CAPACITY, "queue never filled");
            }
            deferred.push(session.error.clone());
        }
        let pressed = session.queue_input(
            target,
            identity,
            Event::Press { node: target.node },
            ptr::null_mut(),
        );
        let error = session.error.clone();
        drop(hold);
        exact_worker_free(raw);
        assert_eq!(deferred, ["", ""], "a geometry reading failed the session");
        assert!(!pressed);
        assert_eq!(error, "worker input QueueFull");
    }
}
