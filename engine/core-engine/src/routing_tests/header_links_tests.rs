use super::*;
use exact_scene::{Chrome, ChromeItem, Covered, Href, NativeEvent, Target};

#[test]
fn routed_header_link_projects_as_chrome_item_and_navigates() {
    let source = r#"
routes nav:
  home "/"
  detail "/detail"

component App:
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h2 "Weight"
              link href=path("detail") testId="add" aria-label="Add a Weigh-In":
                image "symbol:add"
            text "Home"
        if e.name == "detail":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h2 "Detail"
            text "Detail"
"#;
    let plan = contract::compile(source).unwrap();

    for captured in [false, true] {
        let (mut h, _) = host(&plan);
        let (chrome, title) = h
            .scene
            .all_reading_order()
            .into_iter()
            .find_map(|id| h.scene.row::<Chrome>(id).map(|(r, t)| (*r, t.clone())))
            .expect("home Chrome row");
        assert_eq!(title, "Weight");
        assert_eq!(chrome.bar, 0);
        assert_eq!(
            h.scene.row::<Covered>(chrome.header).map(|(c, _)| c.whole),
            Some(1),
            "header is covered by the native bar"
        );

        let items: Vec<_> = h
            .scene
            .all_reading_order()
            .into_iter()
            .filter_map(|id| {
                h.scene
                    .row::<ChromeItem>(id)
                    .map(|(row, spec)| (*row, spec.clone()))
            })
            .collect();
        assert_eq!(items.len(), 1, "trailing header link emitted as ChromeItem");
        let (item, spec) = &items[0];
        assert_eq!(item.route, chrome.node);
        assert_eq!(item.header, chrome.header);
        assert_eq!(item.flags, 1, "trailing and enabled");
        assert_eq!(spec, "0:4:plus14:Add a Weigh-In");

        let (href, destination) = h
            .scene
            .row::<Href>(item.node)
            .expect("projected header link keeps its Href row");
        assert_eq!(href.external, 0);
        assert_eq!(destination, "/detail");

        let revision = h.scene.header.revision;
        let generation = h.scene.item(item.node).unwrap().node.generation;
        let target = Target::new(revision, item.node, generation);
        assert!(
            h.scene.inert(item.node),
            "covered authored link stays hidden"
        );
        assert!(
            h.scene.accepts_target(&target),
            "projected header link accepts native input through header cover"
        );

        let native = Event::Native {
            target,
            kind: NativeEvent::Navigate,
            request: 0,
            value: destination.clone(),
        };
        let event = if captured {
            h.engine
                .admit_shown_input(
                    Event::Shown {
                        revision,
                        generation,
                        input: Box::new(native),
                    },
                    true,
                )
                .expect("captured Navigate on covered header link must be admitted")
        } else {
            native
        };
        assert_eq!(h.engine.post(event), Verdict::Queued);
        assert_eq!(h.engine.run(), Verdict::Accepted);
        assert_eq!(h.engine.url(), "/detail");
    }
}

#[test]
fn header_projects_leading_and_grouped_links_with_buttons_and_gates_disabled_empty_and_inert() {
    let source = r#"
routes nav:
  home "/"
  help "/help"
  detail "/detail"

component App:
  state hits = 0
  action bump:
    hits = hits + 1
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              link href=path("help") testId="help":
                text "Help"
              h2 "Weight"
              row:
                button press=bump testId="filter":
                  text "Filter"
                link href=path("detail") testId="add":
                  text "Add"
                link href=path("detail") disabled=true testId="locked":
                  text "Locked"
                link href="https://example.com" testId="docs" aria-label="Docs":
                  image "symbol:sf/globe"
                link href="" testId="empty":
                  text "Empty"
            text `${hits}`
        if e.name == "help":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h2 "Help"
        if e.name == "detail":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h2 "Detail"
"#;
    let plan = contract::compile(source).unwrap();
    let (mut h, _) = host(&plan);
    let chrome = h
        .scene
        .all_reading_order()
        .into_iter()
        .find_map(|id| h.scene.row::<Chrome>(id).map(|(r, _)| *r))
        .expect("home Chrome row");
    assert_eq!(
        chrome.subtitle, 0,
        "empty-href link child text must not leak as subtitle"
    );

    let mut leading = Vec::new();
    let mut trailing = Vec::new();
    for id in h.scene.all_reading_order() {
        if let Some((row, spec)) = h.scene.row::<ChromeItem>(id) {
            if row.flags & 1 == 0 {
                leading.push((*row, spec.clone()));
            } else {
                trailing.push((*row, spec.clone()));
            }
        }
    }
    leading.sort_by_key(|(r, _)| r.ordinal);
    trailing.sort_by_key(|(r, _)| r.ordinal);

    assert_eq!(leading.len(), 1, "leading link projected");
    assert_eq!(leading[0].0.flags, 0);
    assert_eq!(leading[0].1, "4:Help0:0:");
    assert_eq!(
        h.scene
            .row::<Href>(leading[0].0.node)
            .map(|(r, u)| (r.external, u.as_str())),
        Some((0, "/help"))
    );

    assert_eq!(
        trailing.len(),
        5,
        "button, internal link, disabled link, external link, and disabled empty-href link projected: {trailing:?}"
    );
    assert_eq!(
        (trailing[0].0.flags, trailing[0].1.as_str()),
        (1, "6:Filter0:0:")
    );
    assert!(h.scene.row::<Href>(trailing[0].0.node).is_none());

    assert_eq!(
        (trailing[1].0.flags, trailing[1].1.as_str()),
        (1, "3:Add0:0:")
    );
    assert_eq!(
        h.scene
            .row::<Href>(trailing[1].0.node)
            .map(|(r, u)| (r.external, u.as_str())),
        Some((0, "/detail"))
    );

    assert_eq!(
        (trailing[2].0.flags, trailing[2].1.as_str()),
        (3, "6:Locked0:0:")
    );
    let locked_node = trailing[2].0.node;
    let locked_gen = h.scene.item(locked_node).unwrap().node.generation;
    let locked_target = Target::new(h.scene.header.revision, locked_node, locked_gen);
    assert!(
        !h.scene.accepts_target(&locked_target),
        "disabled header link must be rejected by accepts_target"
    );
    assert_eq!(
        h.engine.admit_shown_input(
            Event::Shown {
                revision: h.scene.header.revision,
                generation: locked_gen,
                input: Box::new(Event::Native {
                    target: locked_target,
                    kind: NativeEvent::Navigate,
                    request: 0,
                    value: "/detail".into(),
                }),
            },
            true,
        ),
        Err(Verdict::Dropped)
    );

    assert_eq!(
        (trailing[3].0.flags, trailing[3].1.as_str()),
        (1, "0:5:globe4:Docs")
    );
    assert_eq!(
        h.scene
            .row::<Href>(trailing[3].0.node)
            .map(|(r, u)| (r.external, u.as_str())),
        Some((1, "https://example.com"))
    );

    assert_eq!(
        (trailing[4].0.flags, trailing[4].1.as_str()),
        (3, "5:Empty0:0:")
    );
    assert!(h.scene.row::<Href>(trailing[4].0.node).is_none());
    let empty_node = trailing[4].0.node;
    let empty_gen = h.scene.item(empty_node).unwrap().node.generation;
    let empty_target = Target::new(h.scene.header.revision, empty_node, empty_gen);
    assert!(
        !h.scene.accepts_target(&empty_target),
        "empty-href header link must be disabled and rejected by accepts_target"
    );
    assert_eq!(
        h.engine.admit_shown_input(
            Event::Shown {
                revision: h.scene.header.revision,
                generation: empty_gen,
                input: Box::new(Event::Native {
                    target: empty_target,
                    kind: NativeEvent::Navigate,
                    request: 0,
                    value: "/detail".into(),
                }),
            },
            true,
        ),
        Err(Verdict::Dropped)
    );

    // Authored inert on the header still blocks captured Navigate on projected header links.
    let inert_plan = contract::compile(&source.replace("header:", "header inert=true:")).unwrap();
    let (mut inert_host, _) = host(&inert_plan);
    let add_id = inert_host
        .scene
        .all_reading_order()
        .into_iter()
        .find(|&id| {
            inert_host
                .scene
                .row::<ChromeItem>(id)
                .is_some_and(|(_, spec)| spec == "3:Add0:0:")
        })
        .expect("Add ChromeItem");
    let add_gen = inert_host.scene.item(add_id).unwrap().node.generation;
    let add_target = Target::new(inert_host.scene.header.revision, add_id, add_gen);
    assert!(!inert_host.scene.accepts_target(&add_target));
    assert_eq!(
        inert_host.engine.admit_shown_input(
            Event::Shown {
                revision: inert_host.scene.header.revision,
                generation: add_gen,
                input: Box::new(Event::Native {
                    target: add_target,
                    kind: NativeEvent::Navigate,
                    request: 0,
                    value: "/detail".into(),
                }),
            },
            true,
        ),
        Err(Verdict::Dropped)
    );
}

#[test]
fn header_link_wrapping_heading_preserves_title_without_emitting_duplicate_item() {
    let source = r#"
routes nav:
  home "/"
  detail "/detail"

component App:
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              link href=path("home") testId="brand":
                h1 "Brand"
              link href=path("detail") testId="add":
                text "Add"
            text "Home"
        if e.name == "detail":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h2 "Detail"
"#;
    let plan = contract::compile(source).unwrap();
    let (h, _) = host(&plan);
    let (chrome, title) = h
        .scene
        .all_reading_order()
        .into_iter()
        .find_map(|id| h.scene.row::<Chrome>(id).map(|(r, t)| (*r, t.clone())))
        .expect("home Chrome row");
    assert_eq!(title, "Brand");
    assert_eq!(chrome.large, 1);

    let items: Vec<_> = h
        .scene
        .all_reading_order()
        .into_iter()
        .filter_map(|id| {
            h.scene
                .row::<ChromeItem>(id)
                .map(|(row, spec)| (*row, spec.clone()))
        })
        .collect();
    assert_eq!(
        items.len(),
        1,
        "only the trailing link becomes a ChromeItem; heading-wrapping link is not duplicated"
    );
    assert_eq!(items[0].0.flags, 1);
    assert_eq!(items[0].1, "3:Add0:0:");
}

#[test]
fn untitled_header_with_empty_href_link_emits_disabled_chrome_item() {
    let source = r#"
routes nav:
  home "/"
  detail "/detail"

component App:
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              link href="" testId="empty":
                text "Add"
            text "Home"
        if e.name == "detail":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h2 "Detail"
"#;
    let plan = contract::compile(source).unwrap();
    let (mut h, _) = host(&plan);
    let (chrome, title) = h
        .scene
        .all_reading_order()
        .into_iter()
        .find_map(|id| h.scene.row::<Chrome>(id).map(|(r, t)| (*r, t.clone())))
        .expect("home Chrome row");
    assert_eq!(chrome.bar, 0);
    assert_eq!(title, "");
    assert_eq!(
        h.scene.row::<Covered>(chrome.header).map(|(c, _)| c.whole),
        Some(1)
    );

    let items: Vec<_> = h
        .scene
        .all_reading_order()
        .into_iter()
        .filter_map(|id| {
            h.scene
                .row::<ChromeItem>(id)
                .map(|(row, spec)| (*row, spec.clone()))
        })
        .collect();
    assert_eq!(
        items.len(),
        1,
        "untitled header with empty-href link must keep a disabled ChromeItem rather than an empty bar"
    );
    let (item, spec) = &items[0];
    assert_eq!(item.flags, 3, "trailing and disabled");
    assert_eq!(spec, "3:Add0:0:");
    assert!(h.scene.row::<Href>(item.node).is_none());

    let revision = h.scene.header.revision;
    let generation = h.scene.item(item.node).unwrap().node.generation;
    let target = Target::new(revision, item.node, generation);
    assert!(!h.scene.accepts_target(&target));
    assert_eq!(
        h.engine.admit_shown_input(
            Event::Shown {
                revision,
                generation,
                input: Box::new(Event::Native {
                    target,
                    kind: NativeEvent::Navigate,
                    request: 0,
                    value: "/detail".into(),
                }),
            },
            true,
        ),
        Err(Verdict::Dropped)
    );
}

#[test]
fn bound_header_link_toggles_between_disabled_and_enabled_in_place() {
    let source = r#"
routes nav:
  home "/"
  detail "/detail"

component App:
  state to = ""
  action toggle:
    to = to == "" ? path("detail") : ""
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h2 "Weight"
              link href=to testId="add":
                text "Add"
            button press=toggle testId="toggle":
              text "Toggle"
        if e.name == "detail":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h2 "Detail"
"#;
    let plan = contract::compile(source).unwrap();
    let (mut h, _) = host(&plan);

    let mut expected_node = None;
    for (step, enabled) in [(0, false), (1, true), (2, false), (3, true)] {
        if step > 0 {
            h.apply(&Op::Press("toggle"));
            assert!(h.apply(&Op::Take).starts_with("taken"));
            assert!(h.apply(&Op::Present).contains("Accepted"));
        }
        let items: Vec<_> = h
            .scene
            .all_reading_order()
            .into_iter()
            .filter_map(|id| {
                h.scene
                    .row::<ChromeItem>(id)
                    .map(|(row, spec)| (*row, spec.clone()))
            })
            .collect();
        assert_eq!(items.len(), 1, "step {step}: ChromeItem stays in place");
        let (item, spec) = &items[0];
        if let Some(node) = expected_node {
            assert_eq!(item.node, node, "step {step}: same ChromeItem node");
        } else {
            expected_node = Some(item.node);
        }
        assert_eq!(spec, "3:Add0:0:");
        assert_eq!(
            item.flags,
            if enabled { 1 } else { 3 },
            "step {step}: expected enabled={enabled}"
        );
        assert_eq!(
            h.scene.row::<Href>(item.node).map(|(_, u)| u.as_str()),
            enabled.then_some("/detail"),
            "step {step}: Href presence"
        );

        let revision = h.scene.header.revision;
        let generation = h.scene.item(item.node).unwrap().node.generation;
        let target = Target::new(revision, item.node, generation);
        assert_eq!(h.scene.accepts_target(&target), enabled, "step {step}");

        let admitted = h.engine.admit_shown_input(
            Event::Shown {
                revision,
                generation,
                input: Box::new(Event::Native {
                    target,
                    kind: NativeEvent::Navigate,
                    request: 0,
                    value: "/detail".into(),
                }),
            },
            true,
        );
        if enabled {
            let event = admitted.expect("step {step}: enabled bound link admits Navigate");
            if step == 3 {
                assert_eq!(h.engine.post(event), Verdict::Queued);
                assert_eq!(h.engine.run(), Verdict::Accepted);
                assert_eq!(h.engine.url(), "/detail");
            }
        } else {
            assert_eq!(admitted, Err(Verdict::Dropped), "step {step}");
        }
    }
}

#[test]
fn a_header_button_owns_its_foreground_even_when_only_a_symbol_names_it() {
    let source = r##"
routes nav:
  home "/"
component App:
  state warning = true
  action change:
    warning = !warning
  view:
    main:
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationBar="auto" color="#3388ff":
          header:
            button press=change testId="delete" aria-label="Delete" color=(warning ? "-exact-system-red" : "light-dark(#133355, #55aaff)"):
              image "symbol:delete"
            h2 "Edit"
            button press=change testId="done" aria-label="Done":
              image "symbol:checkmark"
          text "Home"
"##;
    let plan = contract::compile(source).unwrap();
    let (mut h, _) = host(&plan);
    for (turn, want) in [
        (0xff383cff, 0xff4245ff),
        (0x133355ff, 0x55aaffff),
        (0xff383cff, 0xff4245ff),
    ]
    .into_iter()
    .enumerate()
    {
        if turn > 0 {
            h.apply(&Op::Press("delete"));
            assert!(h.apply(&Op::Take).starts_with("taken"));
            assert!(h.apply(&Op::Present).contains("Accepted"));
        }
        let mut items = 0;
        for id in h.scene.all_reading_order() {
            let Some((_, spec)) = h.scene.row::<ChromeItem>(id) else {
                continue;
            };
            let color = h
                .scene
                .row::<exact_scene::TextColour>(id)
                .map(|(v, _)| (v.light, v.dark));
            if spec.ends_with("Delete") {
                #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
                if turn != 1 {
                    let role = h.scene.row::<exact_scene::ColourRoles>(id).unwrap().0.text;
                    assert_eq!(role, exact_scene::ColourRole::SystemRed);
                    assert_eq!(color, Some((0, 0)));
                    items += 1;
                    continue;
                }
                assert_eq!(color, Some(want), "button foreground at turn {turn}");
            } else {
                assert!(spec.ends_with("Done"));
                assert_eq!(
                    color, None,
                    "the header must leave an unstyled control to the host"
                );
            }
            items += 1;
        }
        assert_eq!(items, 2);
    }
}

#[test]
fn only_uikit_releases_an_enabled_plain_back_action_for_native_pop() {
    use exact_core_plan::{AdmissionHost, StyleColumn};

    let source = r#"routes nav:
  home "/":
    detail "/detail"

component App:
  state editing = true
  action done:
    editing = !editing
  action leave:
    nav = back(nav)
  view:
    main navigationBack="back":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          if e.name == "home":
            text "Home"
          if e.name == "detail":
            header:
              button id="back" press=leave disabled=editing aria-label="Back" testId="previous":
                image "symbol:back"
              text "Edit" role="heading" aria-level=2
              button "Done" press=done testId="done"
"#;
    // Only the portable test host can select UIKit by requesting iOS metrics.
    let host = AdmissionHost::CURRENT;
    let ios_pop = matches!(host, AdmissionHost::Portable | AdmissionHost::UIKit);
    for (case, src, column, intercepts) in [
        ("plain", source.to_owned(), StyleColumn::Ios, !ios_pop),
        (
            "web metrics",
            source.to_owned(),
            StyleColumn::Web,
            host != AdmissionHost::UIKit,
        ),
        (
            "conditional",
            source.replace(
                "    nav = back(nav)",
                "    if !editing:\n      nav = back(nav)",
            ),
            StyleColumn::Ios,
            true,
        ),
        (
            "write",
            source.replace(
                "    nav = back(nav)",
                "    editing = true\n    nav = back(nav)",
            ),
            StyleColumn::Ios,
            true,
        ),
        (
            "sheet",
            source.replace("detail \"/detail\"", "detail \"/detail\" modal"),
            StyleColumn::Ios,
            true,
        ),
    ] {
        let plan = contract::compile(&src).unwrap();
        let mut inputs = crate::failure_tests::test_host(Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        });
        inputs.column = column;
        let mut h = Host {
            engine: CoreEngine::new(&plan, 7, inputs).unwrap(),
            scene: Default::default(),
            last: None,
        };
        h.engine.select_back_guards().unwrap();
        h.engine.open("/detail").unwrap();
        for (step, editing) in [true, false, true, false].into_iter().enumerate() {
            while h.apply(&Op::Present).starts_with("taken") {}
            let detail = h
                .scene
                .entries()
                .into_iter()
                .max_by_key(|(e, _)| e.visit)
                .unwrap()
                .0;
            assert_eq!(
                detail.back_guarded(),
                editing || intercepts,
                "{case} editing={editing}"
            );
            assert_eq!(h.engine.url(), "/detail");
            if editing {
                assert_eq!(h.apply(&Op::Back), "(Queued, Dropped)");
            }
            if step < 3 {
                assert_eq!(h.apply(&Op::Press("done")), "(Queued, Accepted)");
            }
        }
        assert_eq!(h.apply(&Op::Back), "(Queued, Accepted)");
        assert_eq!(h.engine.url(), "/");
    }
}

#[test]
fn routed_header_passive_status_readouts_project_and_refuse_pointer_targets() {
    let source = r#"
routes nav:
  home "/"

component App:
  state hits = 0
  action runAction:
    hits = hits + 1

  view:
    main width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              text "Live" role="status"
              image "symbol:sf/wifi" role="status" aria-label="Online" width=18 height=18
              h1 "Home"
              progress role="status" aria-label="Loading"
              text role="status" testId="inline-parent":
                text "Inline "
                text "Bold" font-weight=700
              row role="status":
                progress
              button role="status":
                text "PassiveBtn"
              button press=runAction aria-label="Settings":
                image "symbol:sf/gear" width=20 height=20
            text "Body"
"#;
    let plan = contract::compile(source).unwrap();
    let (h, _) = host(&plan);
    let rev = h.scene.header.revision;
    let inline_parent = h
        .scene
        .all_reading_order()
        .into_iter()
        .find(|&id| {
            h.scene.item(id).is_some_and(|item| {
                item.node.kind == exact_scene::Kind::Text as u32 && !item.children.is_empty()
            })
        })
        .expect("inline status text parent must exist in scene with child text runs");
    assert!(
        h.scene.row::<ChromeItem>(inline_parent).is_none(),
        "inline status text parent with child runs must not project as a passive leaf readout"
    );
    let summary: Vec<_> = h
        .scene
        .all_reading_order()
        .into_iter()
        .filter_map(|id| {
            h.scene.row::<ChromeItem>(id).map(|(row, spec)| {
                let gen = h.scene.item(row.node).unwrap().node.generation;
                let accepts = h.scene.accepts_target(&Target::new(rev, row.node, gen));
                (row.flags, row.ordinal, spec.as_str(), accepts)
            })
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (32, 0, "4:Live0:0:", false),
            (32, 1, "0:4:wifi6:Online", false),
            (33, 0, "0:0:7:Loading", false),
            (1, 4, "0:4:gear8:Settings", true),
        ],
        "home header must emit leading text and image readouts, trailing progress readout, and trailing button while excluding container status nodes"
    );
}
