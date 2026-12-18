//! Android draws no navigation bar, so a route's authored header stays painted and pressable
//! where a native host would put a bar over it.

#[cfg(exact_native)]
mod wire;

#[cfg(exact_native)]
mod route_header {
    use super::wire::{Mirror, COVERED};
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, DEFAULT_VIEWPORT};

    const APP: &str = r##"
routes nav:
  chats "/":
    settings "/settings"

component App:
  action openSettings:
    nav = push(nav, "/settings")
  action back:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "chats":
          column navigationKey=`${e.id}` navigationScroll="chat-list" position="absolute" inset=0:
            header testId="chats-header":
              text "Chats" role="heading" aria-level=1
              button press=openSettings aria-label="Settings" testId="settings":
                text "Settings"
            list id="chat-list" flex=1:
              text "First"
        if e.name == "settings":
          column navigationKey=`${e.id}` navigationPresentation="modal" position="absolute" inset=0:
            header testId="settings-header":
              text "Settings" role="heading" aria-level=1
              button press=back testId="done":
                text "Done"
            text "Key" testId="settings-body"
"##;

    #[test]
    fn route_headers_stay_painted_and_open_the_next_route() {
        let plan = contract::compile(APP).unwrap().encode();
        let mut session = Session::boot(
            &plan,
            1,
            DEFAULT_VIEWPORT,
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut scene = Mirror::default();
        scene.apply(&session.take_and_acknowledge_delta().unwrap());
        let painted = |scene: &Mirror, test_id: &str| {
            let id = scene
                .by_test_id(test_id)
                .unwrap_or_else(|| panic!("{test_id}"));
            assert_eq!(scene.nodes[&id].flags & COVERED, 0, "{test_id} covered");
            assert!(scene.painted().contains(&id), "{test_id} not painted");
            id
        };
        painted(&scene, "chats-header");
        let gear = painted(&scene, "settings");
        assert!(session.press(scene.revision, gear, scene.nodes[&gear].generation, 1));
        while let Some(delta) = session.take_and_acknowledge_delta() {
            scene.apply(&delta);
        }
        painted(&scene, "settings-header");
        painted(&scene, "settings-body");
        let done = painted(&scene, "done");
        assert!(session.press(scene.revision, done, scene.nodes[&done].generation, 2));
        while let Some(delta) = session.take_and_acknowledge_delta() {
            scene.apply(&delta);
        }
        painted(&scene, "settings");
    }

    /// The engine's default, for a host that puts a native bar over the header, still
    /// covers it: the setter Android calls is what keeps it drawn.
    #[test]
    fn a_native_bar_host_covers_the_header() {
        use exact_engine_api::Engine;
        struct Fixed;
        impl exact_engine_api::StyledPlatform for Fixed {
            fn measure(&self, _: &exact_engine_api::Measurement<'_>) -> exact_engine_api::Metrics {
                exact_engine_api::Metrics {
                    width: 40.0,
                    height: 18.0,
                    baseline: 14.0,
                }
            }
        }
        let host = exact_core_engine::HostInputs {
            viewport: DEFAULT_VIEWPORT,
            platform: Box::new(Fixed),
            column: exact_core_plan::StyleColumn::Ios,
        };
        let mut engine =
            exact_core_engine::CoreEngine::new(contract::compile(APP).unwrap(), 1, host).unwrap();
        engine.open("/").unwrap();
        let revision = engine.take_revision().unwrap().unwrap();
        let mut scene = exact_scene::Snapshot::default();
        scene.apply(&revision).unwrap();
        let headers: Vec<u32> = scene
            .rows::<exact_scene::Chrome>()
            .values()
            .map(|(bar, _)| bar.header)
            .filter(|&header| header != 0)
            .collect();
        assert_eq!(headers.len(), 1);
        assert!(scene.row::<exact_scene::Covered>(headers[0]).is_some());
    }
}
