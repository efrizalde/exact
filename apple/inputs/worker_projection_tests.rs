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
