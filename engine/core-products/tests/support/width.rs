use super::*;

#[test]
fn list_length_selects_a_calculated_width_on_mount_and_update() {
    const WITH: Links = include!(concat!(env!("OUT_DIR"), "/card-width.with.rs"));
    const WITHOUT: Links = include!(concat!(env!("OUT_DIR"), "/card-width.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/card-width.plan"))).unwrap();

    fn check(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        let cards = find(&mut engine, "cards");
        assert!(scene.item(cards).unwrap().children.is_empty());
        for (action, count, width) in [("show", 2, 294.), ("shrink", 1, 342.)] {
            let node = find(&mut engine, action);
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted, "{action}");
            drain_scene(&mut engine, &mut scene);
            let rows = &scene.item(cards).unwrap().children;
            assert_eq!(rows.len(), count);
            for &row in rows {
                assert_eq!(scene.item(row).unwrap().node.width, width);
            }
        }
    }

    check(CoreEngine::new(&plan, 7, measured()).unwrap());
    check(
        CoreEngine::<
            { WITH.data.is_some() },
            { edits(&WITH) },
            { routes(&WITH) },
            { WITH.selection() },
        >::product(&plan, 7, measured(), WITH)
        .unwrap(),
    );
    assert_eq!(WITH.selection() ^ WITHOUT.selection(), GUARD_CALLS);
}
