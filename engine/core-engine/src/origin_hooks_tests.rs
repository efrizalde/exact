use super::*;
use exact_core_eval::{run_marked, run_with_locals, Scope, Step, Trap};
use exact_plan::{ActionsId, SlotsId, Value};

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        Metrics::new(text.chars().count() as f32 * size * 0.5, size, size * 0.8)
    }
}
impl StyledPlatform for Fixed {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs.first().map_or(16., |run| run.style.font_size);
        Platform::measure(self, &text, size, f32::INFINITY)
    }
}

fn host() -> HostInputs {
    HostInputs {
        viewport: DEFAULT_VIEWPORT,
        platform: Box::new(Fixed),
        column: exact_kernel_style::style::metrics::Column::Web,
    }
}

fn compile(source: &str) -> Plan {
    let compiled = contract::compile(source).expect("compile fixture");
    Plan::decode(&compiled.encode()).expect("decode fixture")
}

#[test]
fn action_hook_observes_commits_and_origin_writes_preserve_fallback_facts() {
    let plan = compile(
        r#"component App
  state count = 0
  state pending = true
  action bump
    count = count + 1
  view
    column
      button "Bump" testId="bump" press=bump
      text `${count}/${pending}`
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host()).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    struct CountingHook {
        commits: usize,
        refusals: usize,
        markers: Vec<u32>,
        observed: usize,
    }
    impl ActionHook for CountingHook {
        fn markers(&self, action: ActionsId) -> Option<&[u32]> {
            (action.0 == 0).then_some(&self.markers)
        }
        fn eval_marked(
            &mut self,
            plan: &Plan,
            action: ActionsId,
            steps: &[Step],
            scope: &mut dyn Scope,
            _slot_values: &[Value],
            writes: &mut Vec<(SlotsId, Value)>,
            _journal: &mut Vec<String>,
        ) -> Result<(), Trap> {
            let code = plan.code(plan.actions[action.0 as usize].body);
            run_marked(
                steps,
                code,
                plan,
                scope,
                &self.markers,
                |_, s, locals, _| {
                    self.observed += 1;
                    let arg = exact_core_eval::lower(&[exact_plan::Opcode::Return as u8]).ok();
                    let _ = (s, locals, arg);
                    Ok(None)
                },
            )?;
            writes.push((SlotsId(1), Value::Bool(false)));
            Ok(())
        }
        fn commit_concluded(&mut self, refused: bool) {
            if refused {
                self.refusals += 1;
            } else {
                self.commits += 1;
            }
        }
    }
    let hook = Rc::new(RefCell::new(CountingHook {
        commits: 0,
        refusals: 0,
        markers: vec![0],
        observed: 0,
    }));
    let revision = engine.take_revision().unwrap().unwrap();
    engine.sync_geometry_frames();
    assert!(engine.view.frame_epoch.is_none());
    engine.set_action_hook(Some(hook.clone()));
    engine.sync_geometry_frames();
    assert!(engine.view.frame_epoch.is_some());
    let h = revision.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "bump".into(),
    }) else {
        panic!("find bump button");
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(hook.borrow().observed, 1);
    assert_eq!(hook.borrow().commits, 1);
    assert_eq!(engine.slot_by_name("count"), Some(&Value::Number(1.)));
    assert_eq!(engine.slot_by_name("pending"), Some(&Value::Bool(false)));

    // Refused origin write (wrong type on slot 0) rolls back but installs fallback_facts on slot 1.
    let verdict = engine.apply_origin_writes(
        99,
        vec![(SlotsId(0), Value::str("not-a-number"))],
        Vec::new(),
        || vec![(SlotsId(1), Value::Bool(true))],
    );
    assert_eq!(verdict, Verdict::CommitRefused);
    assert_eq!(hook.borrow().refusals, 1);
    assert_eq!(engine.slot_by_name("count"), Some(&Value::Number(1.)));
    assert_eq!(engine.slot_by_name("pending"), Some(&Value::Bool(true)));

    // A later accepted origin write propagates the direct fact slot cleanly.
    let verdict = engine.apply_origin_writes(
        100,
        vec![(SlotsId(0), Value::Number(2.))],
        Vec::new(),
        Vec::new,
    );
    assert_eq!(verdict, Verdict::Accepted);
    assert_eq!(engine.slot_by_name("count"), Some(&Value::Number(2.)));
    assert_eq!(engine.slot_by_name("pending"), Some(&Value::Bool(true)));
    let _ = run_with_locals;
}

#[test]
fn account_mode_caches_exact_account_and_seals_header_tokens() {
    let plan = compile(
        r#"type Account = {
  state: string,
  subject: string,
  error: string,
}
source remote() -> number:
  url "https://api.example/items"
  header "Authorization" "Bearer {secret:auth.access_token}"
component App:
  resource account = exactAccount() as shape Account else empty()
  resource items = remote() as shape number else empty()
  action refreshAccount:
    refresh account
  view:
    column:
      button "Refresh" testId="refresh" press=refreshAccount
      text `${account.state}/${items}`
"#,
    );
    let mut engine = CoreEngine::new_with_accounts(&plan, 2, host()).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let seal = engine.account_seal().expect("account seal").to_owned();
    assert_eq!(seal.len(), 32);

    let http = engine.take_work();
    assert_eq!(http.len(), 1);
    assert_eq!(
        http[0]
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
            .map(|(_, v)| v.as_str()),
        Some(format!("Bearer \u{1}{seal}auth.access_token\u{1}").as_str())
    );

    let calls = engine.take_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].source, "exactAccount");
    let payload = Value::record(vec![
        Value::str("signed-in"),
        Value::str("user-1"),
        Value::str(""),
    ])
    .to_bytes();
    assert!(engine.admits_reply(&calls[0].capability).is_ok());
    let mut saw_admitted = false;
    let delivered = engine
        .deliver_recorded(&calls[0].capability, Reply::Called(Ok(payload)), |_| {
            saw_admitted = true;
        })
        .unwrap();
    assert_eq!(delivered, Verdict::Accepted);
    assert!(saw_admitted);
    assert_eq!(
        engine.admits_reply(&calls[0].capability),
        Err(Verdict::Consumed)
    );

    // Refreshing exactAccount reuses the cached answer synchronously without issuing a new call.
    let Ok(Answered::Node(Some(refresh))) = engine.sync(Question::Find {
        test_id: "refresh".into(),
    }) else {
        panic!("find refresh");
    };
    assert_eq!(engine.post(Event::Press { node: refresh }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(engine.take_calls().is_empty());
}

#[test]
fn type_from_host_and_clock_to_work_on_core_engine() {
    let plan = compile(
        r#"component App
  state draft = ""
  state ticks = 0
  action edit(next: string)
    draft = next
  action tick
    ticks = ticks + 1
  task pulse mount
    every(5, tick)
  view
    column
      input value=draft input=edit testId="draft" aria-label="Draft"
      text `${draft}/${ticks}`
"#,
    );
    let mut engine = CoreEngine::new(&plan, 3, host()).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    assert_eq!(
        engine.type_from_host("draft", "hello".into()),
        Ok(Some(false))
    );
    assert_eq!(engine.slot_by_name("draft"), Some(&Value::str("hello")));
    assert_eq!(engine.type_from_host("missing", "x".into()), Ok(None));
    assert_eq!(engine.clock_to(12.), Verdict::Accepted);
    assert_eq!(engine.slot_by_name("ticks"), Some(&Value::Number(2.)));
    assert_eq!(engine.now_ms(), 12.);
}

#[test]
fn timers_read_published_frames_and_live_scroll_offsets() {
    use crate::failure_tests::{Host, Op};
    let plan = compile(
        r#"component App
  state tall = false
  state top = 0
  state width = 0
  action grow
    tall = true
  action read
    let item = frame("item")
    let size = measure("item")
    top = item.y
    width = size.width
  task pulse mount
    every(5, read)
  view
    scroll height=80 testId="port"
      column height=(tall ? 50 : 20)
      column id="item" height=200
"#,
    );
    let mut h = Host::new(&plan);
    h.engine.open("/").unwrap();
    assert!(h.apply(&Op::Present).starts_with("taken"));
    let read = |e: &mut CoreEngine, top, width| {
        assert_eq!(e.clock_to(e.now_ms() + 5.), Verdict::Accepted);
        assert_eq!(e.slot_by_name("top"), Some(&Value::Number(top)));
        assert_eq!(e.slot_by_name("width"), Some(&Value::Number(width)));
    };
    #[cfg(debug_assertions)]
    let reads = |e: &CoreEngine| {
        let core = e.session.as_ref().unwrap().core();
        core.counters().reader_row_reads
    };
    #[cfg(debug_assertions)]
    let before = reads(&h.engine);
    assert_eq!(
        h.engine.drive_due_with_live(1., None, None),
        (Verdict::Accepted, false)
    );
    #[cfg(debug_assertions)]
    assert_eq!(reads(&h.engine), before, "no firing");
    read(&mut h.engine, 20., 320.);
    #[cfg(debug_assertions)]
    let before = reads(&h.engine);
    read(&mut h.engine, 20., 320.);
    #[cfg(debug_assertions)]
    assert_eq!(reads(&h.engine), before, "unchanged frames");

    let node = h.node("port");
    assert_eq!(
        h.engine.post(Event::Scroll {
            node,
            motion: ScrollMotion::By(12.),
            position: None,
        }),
        Verdict::Queued
    );
    assert_eq!(h.engine.run(), Verdict::Accepted);
    read(&mut h.engine, 8., 320.);
    h.engine.act_by_name("grow", &[]).unwrap();
    // Until publication, even the new reader sees the previous layout.
    read(&mut h.engine, 8., 320.);
    assert!(h.apply(&Op::Present).starts_with("taken"));
    read(&mut h.engine, 38., 320.);
    assert_eq!(h.apply(&Op::Resize(400.)), "Accepted");
    assert!(h.apply(&Op::Present).starts_with("taken"));
    read(&mut h.engine, 38., 400.);
}

#[test]
fn routed_input_only_rechecks_a_changed_scene_or_route() {
    use crate::failure_tests::{Host, Op};
    let plan = compile(
        r#"routes nav
  home "/"
  next "/next"
source remote() -> number
  url "https://api.example/value"
component App
  resource value = remote() as shape number else empty()
  state count = 0
  state locked = false
  action tick
    count = count + 1
  action lock
    locked = true
  action follow
    nav = go(nav, "/next")
  task pulse mount
    every(5, tick)
  view
    button "Lock" press=lock testId="lock" disabled=locked
"#,
    );
    let mut h = Host::new(&plan);
    h.engine.open("/").unwrap();
    assert!(h.apply(&Op::Take).starts_with("taken"));
    let node = h.node("lock");
    let target = Target::new(
        h.scene.header.revision,
        node,
        h.scene.item(node).unwrap().node.generation,
    );
    let check = |e: &CoreEngine| {
        let checks = std::cell::Cell::new(0);
        let id = e.displayed(target, |scene, target| {
            checks.set(checks.get() + 1);
            scene.accepts_target(target)
        });
        (id.is_some(), checks.get())
    };
    assert_eq!(h.engine.clock_to(5.), Verdict::Accepted);
    assert_eq!(check(&h.engine), (true, 1));
    assert_eq!(
        h.engine.acknowledge(h.last.take().unwrap()),
        Verdict::Accepted
    );
    let work = h.engine.take_work().pop().unwrap();
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: b"3".to_vec(),
    };
    assert_eq!(h.engine.deliver(&work.capability, reply), Verdict::Accepted);
    assert_eq!(check(&h.engine), (true, 1));
    let epoch = h.engine.session.as_ref().unwrap().reader().epoch();
    h.engine.act_by_name("follow", &[]).unwrap();
    assert_eq!(h.engine.session.as_ref().unwrap().reader().epoch(), epoch);
    assert_eq!(check(&h.engine), (true, 2));
    h.apply(&Op::Present);
    assert_eq!(check(&h.engine), (true, 1));

    h.engine.act_by_name("lock", &[]).unwrap();
    assert_eq!(check(&h.engine), (false, 2));
}
