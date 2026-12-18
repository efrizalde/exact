use super::*;

#[test]
fn system_scheme_reaches_the_first_and_next_frames_on_both_owners() {
    use crate::captured::{both, exact_links_create_deferred};
    let bytes = contract::compile(
        r#"type Prefs = { prefersColorScheme: string, safeAreaTop: number }
component App:
  resource vp = exactViewport() as shape Prefs
  view:
    text `${vp.prefersColorScheme}:${vp.safeAreaTop}`
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        for worker in [false, true] {
            let create = if worker {
                exact_worker_create_inputs
            } else {
                both::plain
            };
            let links = if worker {
                ptr::dangling_mut()
            } else {
                exact_links_create_deferred()
            };
            let report = if worker {
                exact_worker_resize_with_window_insets_and_scheme
            } else {
                both::exact_session_resize_with_window_insets_and_scheme
            };
            let geometry = if worker {
                exact_worker_resize_with_window_insets
            } else {
                both::exact_session_resize_with_window_insets
            };
            let open = if worker {
                exact_worker_open
            } else {
                both::exact_session_open
            };
            let raw = create(
                bytes.as_ptr(),
                bytes.len(),
                1,
                390.,
                700.,
                16.,
                Some(measure_fixed),
                links,
            );
            let wake = worker.then(|| attach_wake(raw));
            let mut scene = exact_scene::Snapshot::default();
            let samples = [
                (Some(true), 12., "dark:12"),
                (Some(false), 12., "light:12"),
                (Some(true), 12., "dark:12"),
                (None, 18., "dark:18"),
            ];
            for (index, (scheme, top, expected)) in samples.into_iter().enumerate() {
                let safe = SafeAreaInsets {
                    top,
                    ..Default::default()
                };
                let status = match scheme {
                    Some(dark) => report(
                        raw,
                        390.,
                        700.,
                        16.,
                        safe,
                        false,
                        safe,
                        false,
                        safe,
                        ptr::null(),
                        true,
                        dark,
                    ),
                    None => geometry(
                        raw,
                        390.,
                        700.,
                        16.,
                        safe,
                        false,
                        safe,
                        false,
                        safe,
                        ptr::null(),
                    ),
                };
                assert_eq!(status, 1);
                if index == 0 {
                    assert!(open(raw, b"/".as_ptr(), 1));
                }
                let rev = if let Some(wake) = &wake {
                    wait_revision(raw, wake)
                } else {
                    let raw_rev = both::exact_session_take(raw);
                    assert!(!raw_rev.is_null());
                    let rev = Box::from_raw(raw_rev.cast::<Revision>());
                    assert!(both::exact_session_acknowledge(raw, &receipt(&rev)));
                    rev
                };
                scene.apply(&rev).unwrap();
                let (_, text) = scene
                    .all_reading_order()
                    .into_iter()
                    .find_map(|id| scene.row::<exact_scene::Text>(id))
                    .unwrap();
                assert_eq!(text, expected);
            }
            if worker {
                exact_worker_free(raw);
            } else {
                both::exact_session_free(raw);
            }
        }
    }
}

#[test]
fn shared_windows_keep_the_scheme_seen_by_a_child_at_mount() {
    let bytes = contract::compile(
        r#"type Prefs = { prefersColorScheme: string }
routes nav:
  home "/"
  note "/note" window=reuse
component App:
  resource vp = exactViewport() as shape Prefs
  state shown = true
  view:
    column:
      if shown:
        Reading(scheme=vp.prefersColorScheme, route=top(nav).name)
component Reading:
  props:
    scheme: string
    route: string
  state initial = scheme
  view:
    text `${route}:${initial}/${scheme}`
"#,
    )
    .unwrap()
    .encode();
    let app = exact_core_engine::ExactApp::new(exact_plan::Plan::decode(&bytes).unwrap());
    let viewport = Viewport {
        width: 390.,
        height: 700.,
        font: 16.,
    };
    let mut windows =
        [(1, true, "/", "home"), (2, false, "/note", "note")].map(|(id, primary, url, route)| {
            let mut engine = core_engine(
                &bytes,
                id,
                Box::new(PlatformMeasure(measure_fixed)),
                viewport,
            )
            .unwrap();
            engine.set_rooted(primary);
            engine.attach_app(app.clone(), primary, || {});
            let session = crate::captured::prepare_window(engine, None, false).unwrap();
            (session, url, route, exact_scene::Snapshot::default())
        });
    for (dark, expected) in [(true, "dark/dark"), (false, "dark/light")] {
        for (session, url, route, scene) in &mut windows {
            let sample = WindowInsets {
                system_dark: Some(dark),
                ..Default::default()
            };
            assert_eq!(
                session.engine().unwrap().engine.resize_with_window_insets(
                    viewport,
                    SafeAreaInsets::default(),
                    sample,
                ),
                Verdict::Accepted
            );
            if dark {
                assert!(session.take().is_none());
                assert!(session.open(url));
            }
            let revision = session.take().unwrap();
            assert!(session.acknowledge_revision(receipt(&revision)));
            scene.apply(&revision).unwrap();
            let (_, text) = scene
                .all_reading_order()
                .into_iter()
                .find_map(|id| scene.row::<exact_scene::Text>(id))
                .unwrap();
            assert_eq!(text, &format!("{route}:{expected}"));
        }
    }
}
