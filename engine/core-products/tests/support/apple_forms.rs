use super::*;

#[test]
fn grouped_button_uses_both_colours_when_disabled_depends_on_trim() {
    use exact_kernel_style::style::roles;
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/grouped-button.links.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/grouped-button.plan"
    )))
    .unwrap();
    let mut host = measured();
    host.column = StyleColumn::Ios;
    let mut engine = CoreEngine::<
        { LINKS.data.is_some() },
        { edits(&LINKS) },
        { routes(&LINKS) },
        { LINKS.selection() },
    >::product(&plan, 7, host, LINKS.in_column(StyleColumn::Web))
    .unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let disabled = "-exact-tertiary-label";
    for (step, name) in [disabled, "AccentColor", disabled].into_iter().enumerate() {
        if step > 0 {
            let node = find(&mut engine, "toggle");
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        drain_scene(&mut engine, &mut scene);
        let button = find(&mut engine, "send");
        let label = scene.item(button).unwrap().children[0];
        let (colour, _) = scene.row::<exact_scene::TextColour>(label).unwrap();
        let role = roles::role_of(roles::role(name).unwrap()).unwrap();
        assert_eq!(
            (colour.light, colour.dark),
            (role.light, role.dark),
            "{name}"
        );
    }
}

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

#[test]
fn uikit_length_aliases_match_the_direct_scale_in_generated_and_dynamic_links() {
    const DIRECT: Links = include!(concat!(env!("OUT_DIR"), "/direct.links.rs"));
    const ALIAS: Links = include!(concat!(env!("OUT_DIR"), "/alias.links.rs"));
    const OVERRIDE: Links = include!(concat!(env!("OUT_DIR"), "/override.links.rs"));
    let direct = include_bytes!(concat!(env!("OUT_DIR"), "/direct.plan"));
    let alias = include_bytes!(concat!(env!("OUT_DIR"), "/alias.plan"));
    let overridden = include_bytes!(concat!(env!("OUT_DIR"), "/override.plan"));

    for (column, radius, inset) in [(StyleColumn::Web, 12., 4.), (StyleColumn::Ios, 26., 5.)] {
        if cfg!(exact_native) && column == StyleColumn::Web {
            // Hostless native builds select UIKit through the iOS column.
            continue;
        }
        for (bytes, generated, expected) in [
            (direct.as_slice(), DIRECT, radius),
            (alias.as_slice(), ALIAS, radius),
            (overridden.as_slice(), OVERRIDE, 18.),
        ] {
            let plan = Plan::decode(bytes).unwrap();
            for links in [
                generated.in_column(column),
                exact_core_link::dynamic(column),
            ] {
                #[cfg(not(exact_native))]
                let links = Links {
                    native: Some(&exact_core_plan::native_tables::NativeTables::UIKIT_TEST),
                    ..links
                };
                let mut inputs = measured();
                inputs.column = StyleColumn::Ios;
                let mut engine = CoreEngine::selected(&plan, 1, inputs, links).unwrap();
                engine.open("/").unwrap();
                let mut scene = Snapshot::default();
                for size in [16., 80.] {
                    let viewport = Viewport {
                        width: size,
                        height: size,
                        ..VIEWPORT
                    };
                    assert_eq!(engine.resize(viewport), Verdict::Accepted);
                    drain_scene(&mut engine, &mut scene);
                    let root = scene.roots()[0];
                    let card = scene.item(root).unwrap();
                    assert_eq!([card.node.width, card.node.height], [size; 2]);
                    assert_eq!(scene.item(card.children[0]).unwrap().node.x, inset);
                    let (paint, _) = scene.row::<exact_scene::Paint>(root).unwrap();
                    let corners = [
                        [paint.top_left_x, paint.top_left_y],
                        [paint.top_right_x, paint.top_right_y],
                        [paint.bottom_right_x, paint.bottom_right_y],
                        [paint.bottom_left_x, paint.bottom_left_y],
                    ];
                    assert_eq!(corners, [[expected; 2]; 4], "{column:?} at {size}");
                }
            }
        }
    }
}
