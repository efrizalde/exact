//! Hostless integration tests for native `UITabBarController` + `navigationTabAccessory`
//! projection (`LLP 1059`, `LLP 1212`).

#[cfg(all(exact_native, exact_canvas_images, exact_dynamic_colours))]
mod tab_bar_tests {
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, Viewport};

    fn viewport() -> Viewport {
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        }
    }

    const NATIVE_TABS_APP: &str = r##"
routes nav:
  tab workout "/":
    detail "/detail"
  tab teams "/teams"
  tab search "/search"
component App:
  state badge = 2
  state miniVisible = true
  derive current = top(nav)
  derive minimize = miniVisible ? (badge == 2 ? "on-scroll-down" : "on-scroll-up") : "never"
  action pick(name: string):
    nav = select(nav, name)
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  action toggleMini:
    miniVisible = !miniVisible
  action bumpBadge:
    badge = badge + 1
  view:
    main navigationKey=`${current.id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column":
      column flex=1 min-height=0 position="relative":
        for t in nav.tabs key=t.name:
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0:
            for e in t.stack key=e.id:
              column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0:
                text e.name testId=`page-${e.name}`
                button press=openDetail testId="open-detail":
                  text "OpenDetail"
                button press=toggleMini testId="toggle-mini":
                  text "ToggleMini"
                button press=bumpBadge testId="bump-badge":
                  text "BumpBadge"
      if miniVisible:
        row navigationTabAccessory=true height=52 padding=8 testId="mini-player":
          text "Active Workout 12:34"
          button press=toggleMini testId="mini-close":
            text "StopMini"
      row role="tablist" tab-bar-minimize=minimize testId="tabs" display=(current.name == "detail" ? "none" : "flex") height=56:
        button role="tab" aria-controls="panel-workout" aria-selected=(nav.tab == "workout") press=pick("workout") testId="tab-workout" flex=1:
          image "symbol:home" width=22 height=22
          text "Workout"
        button role="tab" aria-controls="panel-teams" aria-selected=(nav.tab == "teams") press=pick("teams") testId="tab-teams" flex=1:
          image "symbol:person" width=22 height=22
          text "Teams"
          row background-color="#dc2626" border-radius=8:
            text `${badge}`
        button role="tab" rel="search" aria-controls="panel-search" aria-selected=(nav.tab == "search") press=pick("search") testId="tab-search" flex=1:
          image "symbol:search" width=22 height=22
          text "Search"
"##;

    fn find_by_text(session: &Session, label: &str) -> (u32, u32) {
        // Use live `reading_order()` so we locate the button inside the currently active tab!
        for id in session.snapshot().reading_order() {
            if let Some(item) = session.snapshot().item(id) {
                for &child in &item.children {
                    if let Some((_, t)) = session.snapshot().row::<exact_scene::Text>(child) {
                        if t == label {
                            return (id, item.node.generation);
                        }
                    }
                }
            }
        }
        panic!("live node containing text `{label}` not found");
    }

    fn decode_tab_spec(raw: &str) -> (&str, &str, &str) {
        let mut rest = raw;
        let mut next = || {
            let (len, tail) = rest.split_once(':').expect("length-prefixed field");
            let n: usize = len.parse().expect("field length");
            let (field, after) = tail.split_at(n);
            rest = after;
            field
        };
        (next(), next(), next())
    }

    fn portable_tab_bar(session: &Session) -> Option<exact_scene::TabBar> {
        for id in session.snapshot().all_reading_order() {
            if let Some((row, _)) = session.snapshot().row::<exact_scene::TabBar>(id) {
                assert!(
                    session
                        .snapshot()
                        .row::<exact_scene::Covered>(row.node)
                        .is_none(),
                    "Android must keep drawing the authored tabs after each update"
                );
                return Some(*row);
            }
        }
        None
    }

    #[test]
    fn unknown_tab_bar_minimize_behavior_is_rejected() {
        let source = NATIVE_TABS_APP.replace(
            "tab-bar-minimize=minimize",
            r#"tab-bar-minimize="sometimes""#,
        );
        let error = contract::compile(&source).err().expect("invalid behavior");
        assert_eq!(error.id, "lower-attr-value", "{error}");
        assert!(error.message.contains("tab-bar-minimize"), "{error}");
    }

    #[test]
    fn root_symbol_tablist_projects_tab_bar_items_badge_search_hidden_and_dynamic_accessory() {
        let plan = contract::compile(NATIVE_TABS_APP).expect("compile native tabs app");
        assert!(exact_core_link::plan_uses_native_tab_bar(&plan));

        let mut session = Session::boot(
            &plan.encode(),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let _ = session.take_and_acknowledge_delta().unwrap();

        let bar =
            portable_tab_bar(&session).expect("root symbol tablist must publish Table::TabBar");
        assert_eq!(bar.minimize, 2);
        assert_eq!(bar.item_count, 3);
        assert_eq!(bar.selected_index, 0);
        assert_eq!(bar.hidden, 0);
        assert_ne!(bar.outlet, 0, "tab bar must bind its primary outlet");
        assert_ne!(
            bar.accessory, 0,
            "navigationTabAccessory=true must populate TabBar.accessory"
        );
        assert!(
            session
                .snapshot()
                .row::<exact_scene::TabBarAccessory>(bar.accessory)
                .is_some(),
            "navigationTabAccessory must emit Table::TabBarAccessory raising UIKit tier to View"
        );

        // Verify all 3 TabBarItem rows (title, SF Symbol, badge, search flag).
        let children = &session.snapshot().item(bar.node).unwrap().children;
        let items: Vec<_> = children
            .iter()
            .filter_map(|&cid| session.snapshot().row::<exact_scene::TabBarItem>(cid))
            .collect();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].0.ordinal, 0);
        assert_ne!(items[0].0.flags & 1, 0, "first tab initially selected");
        let (title0, symbol0, _) = decode_tab_spec(&items[0].1);
        assert_eq!(title0, "Workout");
        assert!(!symbol0.is_empty());

        assert_eq!(items[1].0.ordinal, 1);
        assert_eq!(decode_tab_spec(&items[1].1).2, "2", "initial badge == 2");

        assert_eq!(items[2].0.ordinal, 2);
        assert_ne!(
            items[2].0.flags & (1 << 2),
            0,
            "rel=\"search\" sets search bit"
        );

        // Pressing the second tab control switches selected_index to 1.
        let tab1_node = items[0].0.node;
        let tab2_node = items[1].0.node;
        let tab2_gen = session.snapshot().item(tab2_node).unwrap().node.generation;
        assert!(session.press(session.snapshot().header.revision, tab2_node, tab2_gen, 10));
        let _ = session.take_and_acknowledge_delta().unwrap();
        let bar2 = portable_tab_bar(&session).expect("tab bar after tab switch");
        assert_eq!(bar2.selected_index, 1);

        // Dynamic badge update updates TabBarItem spec.
        let (bump_id, bump_gen) = find_by_text(&session, "BumpBadge");
        assert!(session.press(session.snapshot().header.revision, bump_id, bump_gen, 20));
        let _ = session.take_and_acknowledge_delta().unwrap();
        let bar = portable_tab_bar(&session).unwrap();
        assert_eq!(bar.selected_index, 1);
        assert_eq!(bar.minimize, 3);
        let (_, spec_after) = session
            .snapshot()
            .row::<exact_scene::TabBarItem>(tab2_node)
            .unwrap();
        assert_eq!(decode_tab_spec(spec_after).2, "3", "badge updated to 3");

        // Unmounting `navigationTabAccessory` dynamically clears `bar.accessory` to 0.
        let (toggle_id, toggle_gen) = find_by_text(&session, "ToggleMini");
        assert!(session.press(
            session.snapshot().header.revision,
            toggle_id,
            toggle_gen,
            30
        ));
        let _ = session.take_and_acknowledge_delta().unwrap();
        let bar3 = portable_tab_bar(&session).expect("tab bar after accessory unmount");
        assert_eq!(bar3.minimize, 1);
        assert_eq!(
            bar3.accessory, 0,
            "unmounted navigationTabAccessory must clear TabBar.accessory"
        );

        // Switch back to first tab (`workout`), then push `/detail` where tablist has display="none" -> `bar.hidden == 1`.
        let tab1_gen = session.snapshot().item(tab1_node).unwrap().node.generation;
        assert!(session.press(session.snapshot().header.revision, tab1_node, tab1_gen, 35));
        let _ = session.take_and_acknowledge_delta().unwrap();
        let (open_id, open_gen) = find_by_text(&session, "OpenDetail");
        assert!(session.press(session.snapshot().header.revision, open_id, open_gen, 40));
        let _ = session.take_and_acknowledge_delta().unwrap();
        let bar4 = portable_tab_bar(&session).expect("tab bar on detail route");
        assert_eq!(
            bar4.hidden, 1,
            "display=\"none\" tablist sets TabBar.hidden == 1"
        );
    }

    #[test]
    fn apple_mode_covers_authored_tablist_while_accepting_native_tab_press_and_respecting_inert() {
        use exact_engine_api::{Engine, Measurement, Metrics, StyledPlatform};
        use exact_scene::Target;

        struct FixedStyled;
        impl StyledPlatform for FixedStyled {
            fn measure(&self, _m: &Measurement<'_>) -> Metrics {
                Metrics {
                    width: 40.0,
                    height: 18.0,
                    baseline: 14.0,
                }
            }
        }

        let plan = contract::compile(NATIVE_TABS_APP).expect("compile native tabs app");
        let host = exact_core_engine::HostInputs {
            viewport: viewport(),
            platform: Box::new(FixedStyled),
            column: exact_core_plan::StyleColumn::Ios,
        };
        let mut engine = exact_core_engine::CoreEngine::new(plan, 1, host).unwrap();
        let _ = engine.open("/").unwrap();
        let rev = engine
            .take_revision()
            .unwrap()
            .expect("initial Apple-mode revision");
        let mut snap = exact_scene::Snapshot::default();
        snap.apply(&rev).unwrap();
        let bar = snap
            .all_reading_order()
            .into_iter()
            .find_map(|id| snap.row::<exact_scene::TabBar>(id).map(|(r, _)| *r))
            .expect("Apple-mode TabBar row");
        assert_eq!(
            snap.row::<exact_scene::Covered>(bar.node)
                .map(|(c, _)| c.whole),
            Some(1),
            "Apple-mode host must emit Covered for projected tablist"
        );
        assert!(
            snap.row::<exact_scene::TabBarAccessory>(bar.accessory)
                .is_some(),
            "Apple-mode host must emit TabBarAccessory"
        );
        let tab2 = snap
            .item(bar.node)
            .unwrap()
            .children
            .iter()
            .copied()
            .find(|&cid| {
                snap.row::<exact_scene::TabBarItem>(cid)
                    .is_some_and(|(item, _)| item.ordinal == 1)
            })
            .expect("second tab item");
        let tab2_gen = snap.item(tab2).unwrap().node.generation;
        assert!(
            snap.accepts_target(&Target::new(snap.header.revision, tab2, tab2_gen)),
            "visible native TabBarItem under Covered tablist must accept native press"
        );

        // Verify invalid navigationTabAccessory values fail closed (P13).
        assert!(contract::compile(
            r#"component App
  view
    row navigationTabAccessory="invalid"
      text "Bad"
"#,
        )
        .is_err());
    }

    #[test]
    fn text_only_and_appearance_none_tablists_stay_unprojected() {
        // Text-only `role="tablist"` (like `apple/tool/tests/navigation/tabbed.contract`) must NOT project.
        let text_only = contract::compile(
            r##"
routes nav:
  tab first "/"
  tab second "/second"
component App:
  action pick(name: string):
    nav = select(nav, name)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column":
      column flex=1 min-height=0 position="relative":
        for t in nav.tabs key=t.name:
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0:
            for e in t.stack key=e.id:
              column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0:
                text e.name
      row role="tablist" height=50:
        button role="tab" aria-controls="panel-first" aria-selected=(nav.tab == "first") press=pick("first"):
          text "First"
        button role="tab" aria-controls="panel-second" aria-selected=(nav.tab == "second") press=pick("second"):
          text "Second"
"##,
        )
        .unwrap();
        assert!(!exact_core_link::plan_uses_native_tab_bar(&text_only));
        let mut s1 = Session::boot(
            &text_only.encode(),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let _ = s1.take_and_acknowledge_delta().unwrap();
        assert!(portable_tab_bar(&s1).is_none());

        // `appearance="none"` tablist (like `apps/shop`) must NOT project.
        let appearance_none = contract::compile(
            r##"
routes nav:
  tab first "/"
  tab second "/second"
component App:
  action pick(name: string):
    nav = select(nav, name)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column":
      column flex=1 min-height=0 position="relative":
        for t in nav.tabs key=t.name:
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0:
            for e in t.stack key=e.id:
              column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0:
                text e.name
      row role="tablist" appearance="none" tab-bar-minimize="on-scroll-down" height=50:
        button role="tab" aria-controls="panel-first" aria-selected=(nav.tab == "first") press=pick("first"):
          image "symbol:home"
          text "First"
        button role="tab" aria-controls="panel-second" aria-selected=(nav.tab == "second") press=pick("second"):
          image "symbol:search"
          text "Second"
"##,
        )
        .unwrap();
        let mut s2 = Session::boot(
            &appearance_none.encode(),
            2,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let _ = s2.take_and_acknowledge_delta().unwrap();
        assert!(portable_tab_bar(&s2).is_none());
    }

    #[test]
    fn tab_bar_preserves_nul_in_title_and_suppresses_hidden_parent_accessory() {
        let plan = contract::compile(
            r##"
routes nav:
  tab first "/"
  tab second "/second"
component App:
  state sep = "\u0000"
  action pick(name: string):
    nav = select(nav, name)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column":
      column flex=1 min-height=0 position="relative":
        for t in nav.tabs key=t.name:
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0:
            for e in t.stack key=e.id:
              column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0:
                text e.name
      column display="none":
        row navigationTabAccessory=true height=44:
          text "Hidden mini player"
        row role="tablist" height=50:
          button role="tab" aria-controls="panel-first" aria-selected=(nav.tab == "first") press=pick("first"):
            image "symbol:home"
            text `Home${sep}Tab`
          button role="tab" aria-controls="panel-second" aria-selected=(nav.tab == "second") press=pick("second"):
            image "symbol:search"
            text "Search"
"##,
        )
        .unwrap();
        let mut session = Session::boot(
            &plan.encode(),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let _ = session.take_and_acknowledge_delta().unwrap();
        let bar = portable_tab_bar(&session).expect("tab bar projects");
        assert_eq!(bar.minimize, 0);
        assert_eq!(bar.hidden, 1, "display: none ancestor marks tab bar hidden");
        assert_eq!(
            bar.accessory, 0,
            "accessory inside display: none parent must not be projected"
        );
        let children = &session.snapshot().item(bar.node).unwrap().children;
        let first_spec = &session
            .snapshot()
            .row::<exact_scene::TabBarItem>(children[0])
            .expect("first tab item")
            .1;
        let (title, symbol, badge) = decode_tab_spec(first_spec);
        assert_eq!(title, "Home\0Tab", "NUL in title must round-trip intact");
        assert_eq!(
            symbol, "house",
            "symbol must not be corrupted by NUL in title"
        );
        assert_eq!(badge, "", "badge must stay empty when title contains NUL");
    }
}
