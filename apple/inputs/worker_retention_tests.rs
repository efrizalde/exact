use super::*;

fn sample_work(ticket: Ticket) -> Work<WorkerCapability> {
    Work {
        capability: WorkerCapability {
            ticket,
            info: CapabilityInfo {
                session: 1,
                generation: 1,
                owner: 1,
                ticket,
                kind: Kind::OneShot,
            },
            #[cfg(exact_mac_calls)]
            app_call: None,
            #[cfg(exact_mac_modules)]
            module: None,
        },
        target: "fetch".into(),
        method: "GET".into(),
        url: "https://example.invalid".into(),
        headers: vec![],
        body: vec![],
        forced: false,
        cacheable: false,
    }
}

#[test]
fn worker_session_reclaims_burst_queues_scroll_cache_and_url_buffer() {
    let plan = contract::compile(
        "component App:\n  state n = 0\n  action inc:\n    n = n + 1\n  view:\n    button press=inc:\n      text `${n}`\n",
    )
    .unwrap()
    .encode();

    unsafe {
        let raw = grid_worker(&plan, 91, 16.);
        assert!(!raw.is_null());
        let session = WorkerGuard(raw);
        let wake = attach_wake(session.0);
        let rev = wait_revision(session.0, &wake);
        let receipt = Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        );
        assert!(exact_worker_acknowledge(session.0, &receipt));

        let s = &mut *session.0.cast::<WorkerSession>();

        // 1. `exact_worker_url` reuses and trims oversized `s.output` buffers.
        s.output = String::with_capacity(4096);
        let mut len = 0usize;
        let ptr = exact_worker_url(session.0, &mut len);
        let url = std::str::from_utf8(slice::from_raw_parts(ptr, len)).unwrap();
        assert_eq!(url, "/");
        assert!(
            s.output.capacity() <= 256,
            "url output buffer stayed oversized: {}",
            s.output.capacity()
        );

        // 2. Single-ticket cancellation fast path and multi-ticket retirement parity.
        s.receive_requests(vec![], vec![42]);
        assert_eq!(s.cancelled_queue.pop_front(), Some(42));
        s.receive_requests(vec![sample_work(10), sample_work(11)], vec![10, 99]);
        assert_eq!(s.work_queue.len(), 1);
        assert_eq!(s.work_queue[0].capability.ticket, 11);
        assert_eq!(s.cancelled_queue.pop_front(), Some(99));
        s.work_queue.clear();

        // 3. Burst work/cancelled queues trim back after carrier poll drains them.
        let burst_work: Vec<_> = (1..=80u64).map(sample_work).collect();
        let burst_cancelled: Vec<_> = (1000..1080u64).collect();
        s.receive_requests(burst_work, burst_cancelled);
        assert!(s.work_queue.capacity() > 32);
        assert!(s.cancelled_queue.capacity() > 32);
        extern "C" fn drop_req(_: *mut c_void, req: *mut c_void) {
            unsafe { exact_worker_carrier_release(req) };
        }
        extern "C" fn ignore_abort(_: *mut c_void, _: u64) {}
        exact_worker_carrier_poll(session.0, ptr::null_mut(), drop_req, ignore_abort);
        assert!(s.work_queue.is_empty());
        assert!(s.cancelled_queue.is_empty());
        assert!(
            s.work_queue.capacity() <= 32,
            "work_queue stayed bloated: {}",
            s.work_queue.capacity()
        );
        assert!(
            s.cancelled_queue.capacity() <= 32,
            "cancelled_queue stayed bloated: {}",
            s.cancelled_queue.capacity()
        );

        // 4. `exact_worker_carrier_deliver` returns exact static status strings.
        let req = Box::into_raw(Box::new(sample_work(500))).cast();
        let reply = Box::into_raw(Box::new(Reply::Response {
            status: 200,
            headers: vec![],
            body: vec![],
        }))
        .cast();
        let mut status_len = 0usize;
        let status_ptr = exact_worker_carrier_deliver(session.0, req, reply, &mut status_len);
        let status = std::str::from_utf8(slice::from_raw_parts(status_ptr, status_len)).unwrap();
        assert_eq!(status, "Accepted");
        exact_worker_carrier_release(req);

        // Stopped/failed session returns "Ended" cleanly.
        let mut ended = WorkerSession::default();
        ended.error = "closed".into();
        let req2 = Box::into_raw(Box::new(sample_work(501))).cast();
        let reply2 = Box::into_raw(Box::new(Reply::Response {
            status: 200,
            headers: vec![],
            body: vec![],
        }))
        .cast();
        let status_ptr2 = exact_worker_carrier_deliver(
            ptr::from_mut(&mut ended).cast(),
            req2,
            reply2,
            &mut status_len,
        );
        let status2 = std::str::from_utf8(slice::from_raw_parts(status_ptr2, status_len)).unwrap();
        assert_eq!(status2, "Ended");
        exact_worker_carrier_release(req2);

        // 5. `last_scroll_offset` stays bounded across stale scroll nodes and clears on whole reset.
        for node in 100..160u32 {
            let target = Target::new(rev.header.revision, node, 1);
            assert!(exact_worker_scrolled(
                session.0,
                rev.header.session,
                rev.header.generation,
                &target,
                f64::from(node),
                1000.0,
                false,
            ));
        }
        assert!(
            s.last_scroll_offset.len() <= 32,
            "last_scroll_offset exceeded bound: {}",
            s.last_scroll_offset.len()
        );
        let btn = rev
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
            .expect("button node");
        let id_ptr = exact_worker_shown_identity(session.0);
        let mut queued = false;
        let t1 = Target::new(rev.header.revision, btn.node, btn.generation);
        assert!(exact_worker_press(session.0, &t1, id_ptr, &mut queued));
        crate::captured::exact_shown_identity_release(id_ptr);
        let rev2 = take_unsettled(session.0, &wake);
        let r2 = Acknowledgement::new(
            rev2.header.session,
            rev2.header.revision,
            rev2.header.generation,
        );
        assert!(exact_worker_refuse(session.0, &r2));
        assert!(exact_worker_resize(session.0, 420., 700., 16.));
        let whole_rev = wait_revision(session.0, &wake);
        assert_eq!(whole_rev.header.whole, 1);
        assert!(
            s.last_scroll_offset.is_empty(),
            "stale scroll offsets survived whole reset: {:?}",
            s.last_scroll_offset
        );
    }
}
