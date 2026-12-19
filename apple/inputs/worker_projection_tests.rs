use super::*;

fn node(rev: &Revision, flag: u32) -> exact_scene::Node {
    *rev.nodes.iter().find(|n| n.flags & flag != 0).unwrap()
}

unsafe fn settle_ack(s: *mut c_void) {
    let session = &*s.cast::<WorkerSession>();
    session.worker.as_ref().unwrap().turns(0).unwrap();
}

unsafe fn visible(s: *mut c_void) -> Arc<mac::Frame> {
    let session = &*s.cast::<WorkerSession>();
    let meta = session.meta.0.lock().unwrap();
    meta.appkit.visible.clone().unwrap()
}

#[cfg(all(exact_host_appkit, exact_native, not(exact_mac_replacements)))]
#[test]
fn seeded_dialog_worker_drains_updates_without_inspecting_replacements() {
    struct Drain {
        session: *mut c_void,
        updates: Vec<(u32, bool)>,
    }
    extern "C" fn receive(
        ctx: *mut c_void,
        kind: u32,
        _: u32,
        _: u32,
        _: u64,
        _: u32,
        _: u32,
        _: u32,
    ) {
        unsafe {
            let drain = &mut *ctx.cast::<Drain>();
            let idle = exact_worker_settled(drain.session, false);
            drain.updates.push((kind, idle));
        }
    }
    let plan = contract::compile(include_str!("scroll_generation.contract"))
        .unwrap()
        .encode();
    unsafe {
        let guard = WorkerGuard(grid_worker(&plan, 14, 16.));
        let s = guard.0;
        let wake = attach_wake(s);
        let frame = wait_revision(s, &wake);
        let button = node(&frame, exact_scene::flag::PRESSABLE);
        let target = Target::new(frame.header.revision, button.node, button.generation);
        let shown = visible(s).shown.unwrap();
        assert!(exact_worker_press(s, &target, &shown, ptr::null_mut()));
        wait_revision(s, &wake);
        settle_ack(s);

        // Seed two commit words in the dialog batch. A replacement scan would
        // acquire a hold and make the otherwise idle worker report unsettled.
        let session = &*s.cast::<WorkerSession>();
        let commit = || mac::WindowUpdate::Host((65, 0));
        session
            .meta
            .0
            .lock()
            .unwrap()
            .appkit
            .updates
            .extend([commit(), commit()]);
        let mut drain = Drain {
            session: s,
            updates: Vec::new(),
        };
        exact_worker_take_window_updates(s, ptr::null(), ptr::from_mut(&mut drain).cast(), receive);
        assert_eq!(drain.updates, [(0, true), (65, true), (65, true)]);
    }
}

#[cfg(exact_mac_replacements)]
#[test]
fn range_commands_keep_one_displayed_revision_across_worker_turns() {
    extern "C" fn receive(
        ctx: *mut c_void,
        kind: u32,
        mode: u32,
        _: u32,
        _: u64,
        _: u32,
        _: u32,
        _: u32,
    ) {
        if kind == 65 && mode <= 3 {
            unsafe { *ctx.cast::<usize>() += 1 };
        }
    }
    let plan = contract::compile(
        r#"component App:
  state draft = "ab"
  state edits = ""
  action replace:
    setRangeText("draft", "x", 0, 1, "select")
    setRangeText("draft", "y", 1, 2, "select")
  action edit(value: string, e: InputEvent):
    draft = value
    match e.data:
      some(data):
        if e.inputType == "insertReplacementText" && e.value == value:
          edits = edits + `${data}:${e.value}:${e.selectionStart}:${e.selectionEnd};`
      none:
        edits = "missing replacement"
  view:
    column:
      button "Replace" press=replace
      input id="draft" value=draft input=edit aria-label="Draft"
      text edits
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let guard = WorkerGuard(grid_worker(&plan, 12, 16.));
        let s = guard.0;
        let wake = attach_wake(s);
        let frame = wait_revision(s, &wake);
        let target =
            |n: exact_scene::Node| Target::new(frame.header.revision, n.node, n.generation);
        let button = target(node(&frame, exact_scene::flag::PRESSABLE));
        let field = target(node(&frame, exact_scene::flag::FIELDINPUT));
        let shown = visible(s).shown.unwrap();
        assert!(exact_worker_press(s, &button, &shown, ptr::null_mut()));
        settle_ack(s);
        let mut commands = 0usize;
        exact_worker_take_window_updates(
            s,
            ptr::null(),
            ptr::addr_of_mut!(commands).cast(),
            receive,
        );
        assert_eq!(commands, 2);
        let batch = exact_worker_hold_revisions(s).unwrap();
        let replace = |request, record: &str| {
            let mut queued = false;
            exact_worker_native(
                s,
                &field,
                &shown,
                exact_scene::NativeEvent::RangeReplacement as u32,
                request,
                record.as_ptr(),
                record.len(),
                &mut queued,
            ) && queued
        };
        assert!(replace(1, "1\nx0 1 none measure\nxb"));
        // The turns reply follows publish, even when the queue emptied after the first edit.
        settle_ack(s);
        assert!(!exact_worker_settled(s, false));
        assert!(replace(2, "1\ny1 2 none measure\nxy"));
        settle_ack(s);
        exact_worker_finish_window_updates(batch);
        let result = wait_revision(s, &wake);
        let texts = revision_texts(&result);
        assert!(texts.contains(&"x:xb:0:1;y:xy:1:2;".into()), "{texts:?}");
        assert!(texts.contains(&"xy".into()));
        assert!(exact_worker_field_settled(s, field.node, field.generation));
        assert!(!replace(3, "1\nz0 1 none measure\nzy"));
    }
}

#[cfg(exact_mac_replacements)]
#[test]
fn command_only_edits_settle_before_their_window_updates() {
    extern "C" fn receive(
        ctx: *mut c_void,
        kind: u32,
        arg: u32,
        _: u32,
        _: u64,
        _: u32,
        _: u32,
        _: u32,
    ) {
        unsafe { (*ctx.cast::<Vec<(u32, u32)>>()).push((kind, arg)) };
    }
    let plan = contract::compile(
        r#"component App:
  action edit(value: string):
    setSelectionRange("draft", 0, 1, "backward")
  view:
    input id="draft" value="ab" input=edit aria-label="Draft"
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let guard = WorkerGuard(grid_worker(&plan, 13, 16.));
        let s = guard.0;
        let wake = attach_wake(s);
        let frame = take_unsettled(s, &wake);
        let node = node(&frame, exact_scene::flag::FIELDINPUT);
        let field = Target::new(frame.header.revision, node.node, node.generation);
        let shown = visible(s).shown.unwrap();
        let settled = || exact_worker_field_settled(s, field.node, field.generation);
        let commands = || {
            let mut words = Vec::<(u32, u32)>::new();
            exact_worker_take_window_updates(
                s,
                ptr::null(),
                ptr::addr_of_mut!(words).cast(),
                receive,
            );
            words
        };
        let mut queued = false;
        assert!(exact_worker_text(
            s,
            &field,
            &shown,
            b"abc".as_ptr(),
            3,
            &mut queued
        ));
        assert!(queued);
        settle_ack(s);
        assert!(commands().is_empty());
        assert!(!settled(), "the previous frame still needs acknowledgement");
        assert!(exact_worker_acknowledge(s, &receipt(&frame)));
        settle_ack(s);
        let selection = commands();
        assert_eq!(selection.first(), Some(&(67, field.node)));
        assert_eq!(selection.last(), Some(&(73, 2)));
        assert!(
            settled(),
            "selection cannot run while its own edit is pending"
        );
        assert!(exact_worker_take(s).is_null());

        let hold = (&*s.cast::<WorkerSession>())
            .worker
            .as_ref()
            .unwrap()
            .hold_revisions();
        let record = b"1\nx0 1 none measure\nxbc";
        assert!(exact_worker_native(
            s,
            &field,
            &shown,
            exact_scene::NativeEvent::RangeReplacement as u32,
            1,
            record.as_ptr(),
            record.len(),
            &mut queued,
        ));
        assert!(queued);
        settle_ack(s);
        assert!(
            !settled(),
            "the earlier projection cannot cover a later edit"
        );
        drop(hold);
        settle_ack(s);
        assert_eq!(commands(), selection);
        assert!(settled());
        assert!(exact_worker_take(s).is_null());
    }
}

#[test]
fn text_updates_skip_static_identifiers_and_plain_scroll_queries() {
    let plan = contract::compile(
        r#"component App:
  state count = 0
  action inc:
    count = count + 1
  view:
    scroll height=120:
      button "Next" press=inc testId="next"
      text(count, testId="counter")
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let s = grid_worker(&plan, 10, 16.);
        let wake = attach_wake(s);
        let mut revision = wait_revision(s, &wake);
        let first = visible(s);
        let button = node(&revision, exact_scene::flag::PRESSABLE);
        let scroll = node(&revision, exact_scene::flag::SCROLLS);
        assert_eq!(first.identifier_visits, 2);
        assert_eq!(
            first.quiet()[&scroll.node],
            (f64::NEG_INFINITY, f64::INFINITY)
        );
        for count in 1..=2 {
            settle_ack(s);
            let target = Target::new(revision.header.revision, button.node, button.generation);
            assert!(exact_worker_press(s, &target, ptr::null(), ptr::null_mut()));
            revision = wait_revision(s, &wake);
            assert!(revision_texts(&revision).contains(&count.to_string()));
            let next = visible(s);
            assert_eq!(next.identifier_visits, 0);
            assert!(next.shares_identifiers(&first));
            assert!(ptr::eq(first.quiet(), next.quiet()));
        }
        exact_worker_free(s);
    }
}

#[test]
fn mounted_scroll_and_literal_name_appear_and_retire_together() {
    extern "C" fn receive(ctx: *mut c_void, _: u32, id: u32, _: *const u8, len: usize) {
        unsafe { *ctx.cast::<(u32, usize)>() = (id, len) };
    }
    let plan = contract::compile(
        r#"component App:
  state open = false
  action toggle:
    open = !open
  view:
    column:
      button "Toggle" press=toggle
      if open:
        scroll height=120 testId="pane":
          text "Contents"
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let s = grid_worker(&plan, 10, 16.);
        let wake = attach_wake(s);
        let mut rev = wait_revision(s, &wake);
        let button = node(&rev, exact_scene::flag::PRESSABLE);
        let mut cursor = ptr::null_mut();
        for open in [true, false, true] {
            settle_ack(s);
            let target = Target::new(rev.header.revision, button.node, button.generation);
            assert!(exact_worker_press(s, &target, ptr::null(), ptr::null_mut()));
            rev = wait_revision(s, &wake);
            let frame = visible(s);
            let mut update = (u32::MAX, usize::MAX);
            cursor =
                exact_worker_identifiers(s, cursor, ptr::from_mut(&mut update).cast(), receive);
            if open {
                let scroll = node(&rev, exact_scene::flag::SCROLLS);
                assert_eq!(update, (scroll.node, 4));
                assert_eq!(
                    frame.quiet()[&scroll.node],
                    (f64::NEG_INFINITY, f64::INFINITY)
                );
            } else {
                assert_eq!(update, (0, 0));
                assert!(frame.quiet().is_empty());
            }
        }
        exact_apple_session::identifiers::exact_identifier_cursor_free(cursor.cast());
        exact_worker_free(s);
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn a_virtual_list_refreshes_its_quiet_interval_on_the_same_scroll_node() {
    let plan = contract::compile(
        r#"component App
  view
    list listStyle="none" virtualized=true height=120 estimated-item-height=40
      for item in range(100) key=item
        text `${item}` height=40
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let s = grid_worker(&plan, 10, 16.);
        let wake = attach_wake(s);
        let rev = wait_revision(s, &wake);
        let first = visible(s);
        let node = node(&rev, exact_scene::flag::SCROLLS);
        let scroll = node.node;
        settle_ack(s);
        let h = rev.header;
        let target = Target::new(h.revision, scroll, node.generation);
        assert!(exact_worker_scrolled(
            s,
            h.session,
            h.generation,
            &target,
            2000.,
            3880.,
            false
        ));
        let jump = wait_revision(s, &wake);
        assert!(revision_texts(&jump).iter().any(|text| text == "50"));
        let second = visible(s);
        assert!(first.quiet().contains_key(&scroll));
        assert!(!second.quiet().contains_key(&scroll));
        exact_worker_free(s);
    }
}
