//! List placement through the AppKit worker's entries (LLP 1172.002.001).
use super::*;

/// A gesture can reach the end and leave it, or leave it and come back, before one
/// rest. Each sample is the reader's on the worker as on the main thread, so the next
/// append follows only a reader at the end (D3).
#[test]
fn a_worker_gesture_keeps_each_sample_as_the_readers() {
    use exact_scene::{flag, ScrollPlacement, Snapshot};
    let plan = contract::compile(
        r#"component App
  state count = 14
  action add
    count = count + 3
  view
    column width="100%" height="100%"
      list virtualized=true listStyle="none" width=320 height=200 flex-shrink=0 estimated-item-height=40 scrollFollowEnd=true
        for i in range(count) key=i
          row width="100%" height=40
            text `Message ${i}`
      button press=add
        text "Add"
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let (bytes, len) = (plan.as_ptr(), plan.len());
        let measure = Some(measure_fixed as _);
        let raw =
            exact_worker_create_inputs(bytes, len, 11, 390., 700., 16., measure, ptr::null_mut());
        let wake = attach_wake(raw);
        assert!(exact_worker_place_lists(raw, 0.5));
        let first = wait_revision(raw, &wake);
        let node = |flag| {
            first
                .nodes
                .iter()
                .find(|n| n.flags & flag != 0)
                .unwrap()
                .node
        };
        let (list, button) = (node(flag::SCROLLS), node(flag::PRESSABLE));
        let mut scene = Snapshot::default();
        scene.apply(&first).unwrap();
        // Run every queued call, then apply and acknowledge what it published.
        let settle = |scene: &mut Snapshot| loop {
            let session = &mut *raw.cast::<WorkerSession>();
            session.worker.as_ref().unwrap().turns(0).unwrap();
            let Some(revision) = session.drain_mailbox() else {
                break;
            };
            scene.apply(&revision).unwrap();
            assert!(exact_worker_acknowledge(raw, &receipt(&revision)));
        };
        let target = |scene: &Snapshot, node: u32| {
            let generation = scene.item(node).unwrap().node.generation;
            Target::new(scene.header.revision, node, generation)
        };
        let placed = |scene: &mut Snapshot, sequence: u32, epoch: u32, offset: f64| {
            let (h, target) = (scene.header, target(scene, list));
            let (session, generation) = (h.session, h.generation);
            assert!(exact_worker_placed(
                raw, session, generation, &target, sequence, epoch, 0, 0., offset, false
            ));
            settle(scene);
        };
        let report = |scene: &mut Snapshot, live: bool, offset: f64, maximum: f64| {
            let (h, target) = (scene.header, target(scene, list));
            let (session, generation) = (h.session, h.generation);
            exact_worker_scroll_interactive(raw, live);
            assert!(exact_worker_scrolled(
                raw, session, generation, &target, offset, maximum, false
            ));
            exact_worker_scroll_interactive(raw, false);
            settle(scene);
        };
        // One gesture: its epoch notice, two live samples, then rest and its report.
        let drag = |scene: &mut Snapshot, epoch: u32, samples: [f64; 2], maximum: f64| {
            placed(scene, 0, epoch, samples[0]);
            report(scene, true, samples[0], maximum);
            report(scene, true, samples[1], maximum);
            placed(scene, 0, epoch, samples[1]);
            report(scene, false, samples[1], maximum);
        };
        let add = |scene: &mut Snapshot| {
            let target = target(scene, button);
            assert!(exact_worker_press(
                raw,
                &target,
                ptr::null(),
                ptr::null_mut()
            ));
            settle(scene);
        };
        // The sequence of the list's outstanding request for its end.
        let end = |scene: &Snapshot| {
            let row = scene.row::<ScrollPlacement>(list);
            row.filter(|(row, _)| row.kind == 0)
                .map(|(row, _)| row.sequence)
        };
        settle(&mut scene);
        assert_eq!(
            end(&scene),
            None,
            "a reader at the start was sent to the end"
        );

        // A reader at the end is followed. The host moves there, answers, and reports.
        drag(&mut scene, 1, [360., 360.], 360.);
        add(&mut scene);
        let sequence = end(&scene).expect("an append lost a reader at the end");
        placed(&mut scene, sequence, 1, 480.);
        report(&mut scene, false, 480., 480.);
        assert_eq!(end(&scene), None, "an answered end stayed outstanding");

        // The gesture's first sample is still at the end, and its second leaves it.
        drag(&mut scene, 2, [480., 120.], 480.);
        add(&mut scene);
        let left = end(&scene);
        // The next one leaves where the reader was, then reaches the end of 20 rows.
        drag(&mut scene, 3, [100., 600.], 600.);
        add(&mut scene);
        let returned = end(&scene).is_some();
        exact_worker_free(raw);
        assert_eq!(
            (left, returned),
            (None, true),
            "an append follows only a reader whose last sample is at the end"
        );
    }
}
