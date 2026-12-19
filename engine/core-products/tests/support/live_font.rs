use super::*;

#[test]
fn interpolated_font_math_mounts_with_the_press() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/live-font.links.rs"));
    let plan = Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/live-font.plan"))).unwrap();
    let host = || HostInputs {
        column: StyleColumn::Ios,
        ..measured()
    };
    fn check(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        for (button, expected) in [("open", 23.), ("change", 21.375)] {
            let node = find(&mut engine, button);
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted, "{button}");
            drain_scene(&mut engine, &mut scene);
            let title = find(&mut engine, "title");
            assert_eq!(scene.row::<exact_scene::Text>(title).unwrap().1, "Today");
            assert_eq!(
                scene.row::<exact_scene::Font>(title).unwrap().0.size,
                expected
            );
        }
        let title = find(&mut engine, "title");
        for (width, font, size) in [(350., 17., 21.), (320., 17., 20.), (320., 9., 18.)] {
            assert_eq!(
                engine.resize(Viewport {
                    width,
                    font,
                    ..VIEWPORT
                }),
                Verdict::Accepted
            );
            drain_scene(&mut engine, &mut scene);
            assert_eq!(scene.row::<exact_scene::Font>(title).unwrap().0.size, size);
        }
    }
    check(CoreEngine::new(&plan, 7, host()).unwrap());
    check(
        CoreEngine::<
            { LINKS.data.is_some() },
            { edits(&LINKS) },
            { routes(&LINKS) },
            { LINKS.selection() },
        >::product(&plan, 7, host(), LINKS.in_column(StyleColumn::Web))
        .unwrap(),
    );
}
