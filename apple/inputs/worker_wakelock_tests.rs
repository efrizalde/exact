use super::*;

#[test]
fn worker_publishes_wakelock_without_a_scene_and_keeps_it_for_resume() {
    use exact_apple_session::WakeRecord;
    let bytes = contract::compile(
        r#"component App:
  state on = false
  action toggle:
    on = !on
  view:
    button "Play" press=toggle wakelock=(on ? "screen" : "none")
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let session = exact_worker_create_inputs(
            bytes.as_ptr(),
            bytes.len(),
            104,
            390.,
            700.,
            17.,
            Some(measure_fixed),
            ptr::null_mut(),
        );
        let wake = attach_wake(session);
        let frame = wait_revision(session, &wake);
        let button = frame
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
            .unwrap();
        let target = Target::new(frame.header.revision, button.node, button.generation);
        let read = || {
            let mut record = WakeRecord::default();
            assert!(commands::exact_worker_wakelock(session, &mut record));
            (record.incarnation, record.revision, record.held)
        };
        assert_eq!(read(), (1, 0, false));
        for (revision, held) in [(1, true), (2, false)] {
            let seen = *wake.count.lock().unwrap();
            let mut queued = false;
            assert!(exact_worker_press(session, &target, ptr::null(), &mut queued) && queued);
            assert_eq!(
                wake.wait_for_increment(seen, Duration::from_secs(5)),
                seen + 1
            );
            assert!(exact_worker_take(session).is_null());
            assert_eq!(read(), (1, revision, held));
            assert_eq!(read(), (1, revision, held));
        }
        exact_worker_free(session);
    }
}
