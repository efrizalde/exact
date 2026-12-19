//! Integration tests for `WorkerSession` batched HTTP delivery and LLP 1250.001 D2 motion order.
use super::*;

fn card_plan(count: usize) -> Vec<u8> {
    let mut src = String::from(
        "type Card = { title: string, score: number }\n\
         type Follow = { tag: string }\n",
    );
    for i in 0..count {
        src.push_str(&format!(
            "source card{i}() -> Card:\n  url \"https://api.example/card/{i}\"\n"
        ));
    }
    src.push_str(
        "source followCard(name: string) -> Follow:\n  url \"https://api.example/follow/{name}\"\n\
         component App:\n  state scroll_y = 0\n  action onScroll(x: number, y: number, e: ScrollEvent):\n    scroll_y = y\n",
    );
    for i in 0..count {
        let keep = if i == 0 { " keep" } else { "" };
        src.push_str(&format!(
            "  resource c{i} = card{i}() as shape Card else empty(){keep}\n"
        ));
    }
    src.push_str(
        "  resource follow = followCard(c3.title) when c3.score > 0 as shape Follow else empty()\n\
         \x20 view:\n\
         \x20   scroll width=\"100%\" height=600 scroll=onScroll:\n\
         \x20     column:\n\
         \x20       text `scroll:${scroll_y}`\n\
         \x20       text `follow:${follow.tag}`\n",
    );
    for i in 0..count {
        src.push_str(&format!(
            "        text (failed(c{i}) ? `err:{i}` : `${{c{i}.title}}:${{c{i}.score}}`)\n"
        ));
    }
    contract::compile(&src).unwrap().encode()
}

fn card_worker(origin: f64) -> WorkerCore {
    let engine = core_engine(
        &card_plan(4),
        212,
        Box::new(PlatformMeasure(measure_fixed)),
        Viewport {
            width: 390.,
            height: 700.,
            font: 16.,
        },
    )
    .unwrap();
    WorkerCore {
        loaded: Loaded::with_turn_count(engine, Faults::default(), BODY_CEILING, |e| {
            e.next_turn_index() as usize
        }),
        meta: Default::default(),
        fixtures_rx: Default::default(),
        clock: Arc::new(Mutex::new(SharedClock {
            now_fn: Some(test_fixed_uptime),
            host_origin: Some(origin),
            ..SharedClock::default()
        })),
        pending_signals: Default::default(),
        pending_shown: Default::default(),
        pending_kept_seed: Default::default(),
        #[cfg(all(exact_host_appkit, exact_native))]
        requests: Default::default(),
        recovery: mac::Recovery::Ready,
        deadline_changed: false,
        #[cfg(exact_mac_modules)]
        modules: Default::default(),
        live_scroll_nodes: Default::default(),
        live_exchanges: Default::default(),
        delivery_pending: false,
        #[cfg(target_os = "macos")]
        delivery_burst: false,
    }
}

#[test]
fn each_reply_samples_the_clock_but_kept_answers_wait_for_publication() {
    let origin = unsafe { test_fixed_uptime() };
    let mut core = card_worker(origin);
    core.open("/").unwrap();
    let work = core.take_work();
    assert_eq!(work.len(), 4);
    core.meta.0.lock().unwrap().kept_bytes.take();
    for (request, now) in work.iter().zip([10_000, 20_000]) {
        core.clock.lock().unwrap().host_origin = Some(origin - now as f64);
        let reply = Reply::Response {
            status: 200,
            headers: vec![],
            body: br#"{"title":"live","score":1}"#.to_vec(),
        };
        assert_eq!(core.deliver(&request.capability, reply), Verdict::Accepted);
        assert_eq!(core.loaded.now(), now);
        assert!(core.meta.0.lock().unwrap().kept_bytes.is_none());
    }
    core.take_work();
    assert!(core.meta.0.lock().unwrap().kept_bytes.is_some());
}

#[cfg(target_os = "macos")]
#[test]
fn only_a_batch_with_a_live_reply_arms_idle_relief() {
    let mut core = card_worker(unsafe { test_fixed_uptime() });
    core.open("/").unwrap();
    let request = core.take_work().pop().unwrap();
    let reply = || Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"title":"live","score":1}"#.to_vec(),
    };
    let armed = |core: &WorkerCore| core.meta.0.lock().unwrap().idle_relief.armed();
    // Start dormant, with no callback left over from opening the route.
    core.meta = Default::default();
    assert_eq!(
        core.deliver(&request.capability, reply()),
        Verdict::Accepted
    );
    assert_eq!(core.deliver(&request.capability, reply()), Verdict::Dropped);
    assert!(!armed(&core));
    core.take_work();
    assert!(armed(&core));

    core.meta = Default::default();
    assert_eq!(core.deliver(&request.capability, reply()), Verdict::Dropped);
    core.take_work();
    assert!(!armed(&core));
}

#[test]
fn worker_session_publishes_26_replies_with_errors_kept_answers_and_followup() {
    let count = 26;
    let plan = card_plan(count);

    struct PollState {
        started: Vec<*mut c_void>,
    }
    extern "C" fn on_start(ctx: *mut c_void, req: *mut c_void) {
        unsafe { (*ctx.cast::<PollState>()).started.push(req) };
    }
    extern "C" fn on_abort(_: *mut c_void, _: u64) {}

    unsafe {
        let guard = WorkerGuard(grid_worker(&plan, 210, 16.0));
        let session = guard.0;
        let wake = attach_wake(session);
        let rev1 = wait_revision(session, &wake);

        let mut poll = PollState {
            started: Vec::new(),
        };
        exact_worker_carrier_poll(session, ptr::from_mut(&mut poll).cast(), on_start, on_abort);
        assert_eq!(
            poll.started.len(),
            count,
            "expected 26 initial HTTP requests"
        );

        let scroll_node = rev1
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
            .expect("scroll node");
        let scroll_target = Target::new(
            rev1.header.revision,
            scroll_node.node,
            scroll_node.generation,
        );

        // Hold worker inside a scroll wake (also activating AppKit continuous scroll state)
        // so all 26 ready deliveries enqueue together before the next handover.
        let ws = &mut *session.cast::<WorkerSession>();
        ws.worker.as_ref().unwrap().turns(0).unwrap();
        let hold = wake.count.lock().unwrap();
        assert!(exact_worker_scrolled(
            session,
            rev1.header.session,
            rev1.header.generation,
            &scroll_target,
            12.0,
            400.0,
            false,
        ));
        let scrolled = (*session.cast::<WorkerSession>())
            .take_waiting_ms(5000)
            .expect("scroll revision");
        let base_rev = scrolled.header.revision;
        assert!(exact_worker_acknowledge(session, &receipt(&scrolled)));

        for (i, req) in poll.started.drain(..).enumerate() {
            let reply = if i == 12 {
                crate::transport::exact_carrier_failure(c"network-down".as_ptr(), 0)
            } else {
                let r = crate::transport::exact_carrier_response(200);
                let body = format!(r#"{{"title":"Card{i}","score":{}}}"#, i + 1);
                crate::transport::exact_carrier_body(r, body.as_ptr(), body.len());
                r
            };
            let mut v_len = 0;
            let v_ptr = exact_worker_carrier_deliver(session, req, reply, &mut v_len);
            let verdict = std::str::from_utf8(slice::from_raw_parts(v_ptr, v_len)).unwrap();
            assert_eq!(verdict, "Accepted");
            exact_worker_carrier_release(req);
        }
        drop(hold);

        let rev2 = wait_revision(session, &wake);
        assert_eq!(
            rev2.header.revision,
            base_rev + 1,
            "expected one revision for the 26 ready replies"
        );
        let texts = revision_texts(&rev2);
        assert!(texts.iter().any(|t| t == "Card0:1"), "card 0 must render");
        assert!(
            texts.iter().any(|t| t == "err:12"),
            "error reply #12 must render"
        );
        assert!(
            texts.iter().any(|t| t == "Card25:26"),
            "first handover must include reply 26, got {:?}",
            &texts[..texts.len().min(8)]
        );

        let mut kept_len = 0;
        let kept_ptr = exact_worker_carrier_take_kept(session, &mut kept_len);
        assert!(
            !kept_ptr.is_null() && kept_len > 0,
            "kept bytes must be published once"
        );
        crate::transport::exact_carrier_free_bytes(kept_ptr.cast_mut(), kept_len);

        exact_worker_carrier_poll(session, ptr::from_mut(&mut poll).cast(), on_start, on_abort);
        assert_eq!(
            poll.started.len(),
            1,
            "follow-up request must not be dropped"
        );
        let follow_req = poll.started.pop().unwrap();
        let mut url_len = 0;
        let url_ptr = exact_worker_carrier_url(follow_req, &mut url_len);
        let url = std::str::from_utf8(slice::from_raw_parts(url_ptr, url_len)).unwrap();
        assert!(
            url.ends_with("/follow/Card3"),
            "unexpected follow-up url: {url}"
        );
        exact_worker_carrier_release(follow_req);

        assert!(take_worker_error(session).is_empty());
    }
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn worker_session_preserves_two_step_hover_and_scroll_action_order() {
    let mut src = String::from(
        "component App:\n\
         \x20 state hovered = -1\n\
         \x20 state hover_runs = 0\n\
         \x20 state scroll_runs = 0\n\
         \x20 state last_scroll_hovered = -99\n\
         \x20 state offset = 0\n\
         \x20 state clicks = 0\n\
         \x20 action onHover(idx: number, entered: bool):\n\
         \x20   hover_runs = hover_runs + 1\n\
         \x20   if entered:\n\
         \x20     hovered = idx\n\
         \x20   elif hovered == idx:\n\
         \x20     hovered = -1\n\
         \x20 action onScroll(x: number, y: number, e: ScrollEvent):\n\
         \x20   scroll_runs = scroll_runs + 1\n\
         \x20   last_scroll_hovered = hovered\n\
         \x20   offset = y\n\
         \x20 action onClick:\n\
         \x20   clicks = clicks + 1\n\
         \x20 view:\n\
         \x20   column width=\"100%\":\n\
         \x20     text `state:${hovered}:${hover_runs}:${scroll_runs}:${last_scroll_hovered}:${offset}:${clicks}`\n\
         \x20     button \"Tap\" press=onClick\n\
         \x20     scroll width=\"100%\" height=120 scroll=onScroll:\n\
         \x20       column width=\"100%\":\n",
    );
    for i in 0..4 {
        src.push_str(&format!(
            "          box height=30 flex-shrink=0 hover=onHover({i}):\n\
             \x20           text `Row {i}`\n"
        ));
    }
    let plan = contract::compile(&src).unwrap().encode();
    let viewport = Viewport {
        width: 400.0,
        height: 400.0,
        font: 16.0,
    };
    let mut worker = WorkerSession::start(
        move |_| {
            let mut engine = core_engine(
                &plan,
                211,
                Box::new(PlatformMeasure(measure_fixed)),
                viewport,
            )?;
            engine.install_hover_receiver();
            Ok(engine)
        },
        true,
        400.0,
    );
    let raw = ptr::from_mut(&mut worker).cast::<c_void>();
    unsafe {
        let wake = attach_wake(raw);
        let rev1 = wait_revision(raw, &wake);
        let id_ptr = exact_worker_shown_identity(raw);
        assert!(!id_ptr.is_null());

        let scroll_node = rev1
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
            .expect("scroll node");
        let button_node = rev1
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
            .expect("button node");
        let hover_nodes: Vec<_> = rev1
            .nodes
            .iter()
            .filter(|n| n.flags & exact_scene::flag::NATIVEHOVER != 0)
            .copied()
            .collect();
        assert_eq!(hover_nodes.len(), 4, "expected 4 hoverable rows");

        let ws = &mut *raw.cast::<WorkerSession>();
        ws.worker.as_ref().unwrap().turns(0).unwrap();

        // Hold the worker inside a resize wake so the two-step hover+scroll sequence queues together.
        let hold = wake.count.lock().unwrap();
        ws.worker
            .as_ref()
            .unwrap()
            .resize(Viewport {
                width: 410.0,
                height: 400.0,
                font: 16.0,
            })
            .unwrap();
        let resized = ws.take_waiting_ms(5000).expect("resize");
        let h = resized.header;
        assert!(exact_worker_acknowledge(raw, &receipt(&resized)));

        let row = |idx: usize| {
            let n = hover_nodes[idx];
            Target::new(h.revision, n.node, n.generation)
        };
        let scroll_target = Target::new(h.revision, scroll_node.node, scroll_node.generation);
        let btn_target = Target::new(h.revision, button_node.node, button_node.generation);
        let mut queued = false;

        for (index, offset) in [(0, 20.0), (1, 40.0)] {
            for (target, kind) in [(row(index), 8), (row(index + 1), 7)] {
                assert!(exact_worker_native(
                    raw,
                    &target,
                    id_ptr,
                    kind,
                    0,
                    ptr::null(),
                    0,
                    &mut queued
                ));
            }
            assert!(exact_worker_scrolled(
                raw,
                h.session,
                h.generation,
                &scroll_target,
                offset,
                840.0,
                false,
            ));
        }
        assert!(exact_worker_press(raw, &btn_target, id_ptr, &mut queued));
        assert!(queued);

        drop(hold);
        let ws = &mut *raw.cast::<WorkerSession>();
        ws.worker.as_ref().unwrap().turns(0).unwrap();
        let rev = ws.drain_mailbox().expect("settled revision");
        let texts = revision_texts(&rev);
        assert!(
            texts.iter().any(|t| t == "state:2:4:2:2:40:1"),
            "expected hovered=2, hover_runs=4, scroll_runs=2, last_scroll_hovered=2, offset=40, clicks=1; got {:?}",
            &texts[..texts.len().min(6)]
        );
        assert!(
            take_worker_error(raw).is_empty(),
            "two-step sequence must leave session error empty"
        );
        crate::captured::exact_shown_identity_release(id_ptr);
    }
}
