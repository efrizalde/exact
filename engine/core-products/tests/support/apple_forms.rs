use super::*;

#[test]
fn apple_grouped_cards_retain_the_window_ground_and_authored_fills() {
    const MAC: Links = include!(concat!(env!("OUT_DIR"), "/apple-form-mac.rs"));
    const IOS: Links = include!(concat!(env!("OUT_DIR"), "/apple-form-ios.rs"));
    let plan = Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/apple-form.plan"))).unwrap();
    const THEMED: Links = include!(concat!(env!("OUT_DIR"), "/apple-form-themed.rs"));
    let theme = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/apple-themed.plan"
    )))
    .unwrap();
    let solid = (0xffffffff, 0x1c1c1eff, 26.);
    let grey = (0xf2f2f7ff, 0x000000ff, 0.);
    let overlay = (0x00000008, 0xffffff08, 10.);
    for (plan, links, expected, ground) in [
        (
            &theme,
            Some(THEMED),
            (0xc8102eff, 0xc8102eff, 10.),
            (0xabcdeeff, 0xabcdeeff, 0.),
        ),
        (&plan, Some(IOS), solid, grey),
        (&plan, Some(MAC), overlay, (0, 0, 0.)),
        (&plan, None, overlay, (0, 0, 0.)),
    ] {
        let mut inputs = measured();
        let mut engine = if let Some(links) = links {
            CoreEngine::product(plan, 1, inputs, links.in_column(StyleColumn::Web))
        } else {
            inputs.column = StyleColumn::Mac;
            CoreEngine::new(plan, 1, inputs)
        }
        .unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        let paint = |id| {
            scene
                .row::<exact_scene::Paint>(id)
                .map_or((0, 0, 0.), |(p, _)| {
                    (p.background_light, p.background_dark, p.top_left_x)
                })
        };
        let card = scene.parent(find(&mut engine, "item")).unwrap();
        let bare = scene.parent(find(&mut engine, "bare")).unwrap();
        assert_eq!(paint(card), expected);
        assert_eq!(paint(bare), (0, 0, 0.));
        assert_eq!(paint(find(&mut engine, "form")), ground);
        assert_eq!(paint(find(&mut engine, "custom")), grey);
        assert_eq!(paint(find(&mut engine, "authored")), solid);
    }
}
