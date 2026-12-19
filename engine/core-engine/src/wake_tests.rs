//! LLP 1172.008.001 D1, D2: the holders and the result committed with them.
use super::*;

fn slot(n: u32) -> SlotId {
    SlotId {
        slot: n,
        generation: 0,
    }
}

/// Nodes by slot: parent, whether hidden, and mount generation.
#[derive(Default)]
struct Tree(BTreeMap<SlotId, (Option<SlotId>, bool, u32)>);

impl Tree {
    fn with(nodes: &[(u32, Option<u32>, bool)]) -> Self {
        let mut tree = Self::default();
        for &(id, parent, hidden) in nodes {
            tree.set(id, parent, hidden);
        }
        tree
    }

    fn set(&mut self, id: u32, parent: Option<u32>, hidden: bool) {
        let mount = self.0.get(&slot(id)).map_or(1, |n| n.2);
        self.0.insert(slot(id), (parent.map(slot), hidden, mount));
    }

    fn judge(&self, id: SlotId) -> Option<Judged> {
        self.judge_with(id, true)
    }

    /// `hiding` false is the seeded fault: a judge that ignores hidden ancestors.
    fn judge_with(&self, id: SlotId, hiding: bool) -> Option<Judged> {
        let &(_, _, mount) = self.0.get(&id)?;
        let (mut eligible, mut chain, mut at) = (true, Vec::new(), Some(id));
        while let Some(s) = at {
            let Some(&(parent, hidden, _)) = self.0.get(&s) else {
                break;
            };
            eligible &= !(hiding && hidden);
            chain.push((s, hidden, parent));
            at = parent;
        }
        Some(Judged {
            mount,
            eligible,
            chain,
        })
    }

    fn touch(&self, wake: &mut Holders, id: u32) {
        let (parent, hidden, _) = self.0[&slot(id)];
        wake.touched(slot(id), hidden, parent, |s| self.judge(s));
    }
}

fn held(wake: &mut Holders) -> (bool, u64) {
    wake.commit();
    (wake.state().held, wake.state().revision)
}

#[test]
fn two_holders_keep_the_result_until_the_last_withdraws() {
    let tree = Tree::with(&[(0, None, false), (1, Some(0), false), (2, Some(0), false)]);
    let mut wake = Holders::default();
    wake.open();
    wake.observe(slot(1), 1, true, |s| tree.judge(s));
    assert_eq!(held(&mut wake), (true, 1));
    wake.observe(slot(2), 1, true, |s| tree.judge(s));
    assert_eq!(
        held(&mut wake),
        (true, 1),
        "a second holder is no new revision"
    );
    wake.observe(slot(1), 1, false, |s| tree.judge(s));
    assert_eq!(held(&mut wake), (true, 1), "the second holder still holds");
    wake.observe(slot(2), 1, false, |s| tree.judge(s));
    assert_eq!(held(&mut wake), (false, 2));
    assert_eq!(wake.len(), 0);
}

#[test]
fn a_hidden_ancestor_withdraws_its_holders_and_showing_it_restores_them() {
    let mut tree = Tree::with(&[(0, None, false), (1, Some(0), false), (2, Some(1), false)]);
    let mut wake = Holders::default();
    wake.observe(slot(2), 1, true, |s| tree.judge(s));
    assert_eq!(held(&mut wake), (true, 1));
    tree.set(1, Some(0), true);
    tree.touch(&mut wake, 1);
    assert_eq!(held(&mut wake), (false, 2));
    tree.set(1, Some(0), false);
    tree.touch(&mut wake, 1);
    assert_eq!(held(&mut wake), (true, 3));
    tree.set(1, Some(0), true);
    tree.touch(&mut wake, 1);
    assert_eq!(held(&mut wake), (false, 4));
    // The seeded fault: a judge that ignores hidden ancestors still holds.
    let mut blind = Holders::default();
    blind.observe(slot(2), 1, true, |s| tree.judge_with(s, false));
    assert_eq!(held(&mut blind), (true, 1), "the seeded judge must differ");
}

/// Review finding: a parent that hides and asks for the lock in one turn must not leave a
/// holder under it contributing, whichever row the revision reads first.
#[test]
fn a_parent_that_hides_and_asks_in_one_turn_withdraws_its_children() {
    for parent_first in [true, false] {
        let mut tree = Tree::with(&[
            (0, None, false),
            (1, Some(0), false),
            (2, Some(1), false),
            (3, Some(1), false),
            (4, Some(3), false),
        ]);
        let mut wake = Holders::default();
        wake.observe(slot(2), 1, true, |s| tree.judge(s));
        wake.observe(slot(4), 1, true, |s| tree.judge(s));
        assert_eq!(held(&mut wake), (true, 1));
        // Node 1 hides and asks; node 3 under it changes too (its layout moved).
        tree.set(1, Some(0), true);
        let mut rows = vec![1, 3];
        if !parent_first {
            rows.reverse();
        }
        let now = |id: u32| {
            let (parent, hidden, _) = tree.0[&slot(id)];
            (slot(id), Some((hidden, parent)))
        };
        wake.changed(rows.iter().map(|&id| now(id)), |s| tree.judge(s));
        for &id in &rows {
            wake.observe(slot(id), 1, id == 1, |s| tree.judge(s));
        }
        assert_eq!(held(&mut wake), (false, 2), "parent first {parent_first}");
    }
}

#[test]
fn an_unrelated_change_judges_no_holder() {
    let tree = Tree::with(&[
        (0, None, false),
        (1, Some(0), false),
        (2, Some(1), false),
        (3, Some(0), false),
    ]);
    let mut wake = Holders::default();
    wake.observe(slot(2), 1, true, |s| tree.judge(s));
    let visits = wake.visits();
    // A sibling's edit, an ancestor whose layout moved, and the holder's own text.
    tree.touch(&mut wake, 3);
    tree.touch(&mut wake, 0);
    tree.touch(&mut wake, 1);
    wake.observe(slot(2), 1, true, |_| {
        panic!("an unchanged holder is judged")
    });
    assert_eq!(wake.visits(), visits);
    assert_eq!(held(&mut wake), (true, 1));
}

#[test]
fn a_moved_ancestor_judges_its_holders_where_they_are_now() {
    let mut tree = Tree::with(&[
        (0, None, false),
        (1, Some(0), false),
        (2, Some(1), false),
        (5, Some(0), true),
    ]);
    let mut wake = Holders::default();
    wake.observe(slot(2), 1, true, |s| tree.judge(s));
    assert_eq!(held(&mut wake), (true, 1));
    tree.set(1, Some(5), false);
    tree.touch(&mut wake, 1);
    assert_eq!(held(&mut wake), (false, 2), "moved under a hidden node");
}

#[test]
fn a_removed_or_recycled_row_withdraws() {
    let mut tree = Tree::with(&[(0, None, false), (1, Some(0), false), (2, Some(1), false)]);
    let mut wake = Holders::default();
    wake.observe(slot(2), 1, true, |s| tree.judge(s));
    assert_eq!(held(&mut wake), (true, 1));
    // The subtree leaves: the delta names its root alone.
    tree.0.remove(&slot(1));
    tree.0.remove(&slot(2));
    wake.removed(slot(1), |s| tree.judge(s));
    assert_eq!(held(&mut wake), (false, 2));
    assert_eq!(wake.len(), 0);
    // A recycled slot under a new mount generation is a new holder, judged afresh.
    tree.set(1, Some(0), false);
    tree.set(2, Some(1), false);
    wake.observe(slot(2), 1, true, |s| tree.judge(s));
    let visits = wake.visits();
    tree.0.get_mut(&slot(2)).unwrap().2 = 2;
    wake.observe(slot(2), 2, true, |s| tree.judge(s));
    assert_eq!(wake.visits(), visits + 1);
    assert_eq!(wake.len(), 1);
}

#[test]
fn a_whole_read_replaces_the_holders_only_when_it_succeeds() {
    let tree = Tree::with(&[(0, None, false), (1, Some(0), false), (2, Some(0), false)]);
    let mut wake = Holders::default();
    wake.open();
    wake.observe(slot(1), 1, true, |s| tree.judge(s));
    held(&mut wake);
    // A fault partway leaves the holders and the result as they were.
    let rows = [Ok((slot(2), 1)), Err("fault")].into_iter();
    assert!(wake.rebuilt(rows, |s| tree.judge(s)).is_err());
    assert_eq!((wake.len(), held(&mut wake)), (1, (true, 1)));
    // A read that succeeds keeps the result's stamp and replaces the holders.
    let fresh = wake.rebuilt([Ok::<_, ()>((slot(2), 1))].into_iter(), |s| tree.judge(s));
    wake = fresh.unwrap();
    assert_eq!((wake.len(), wake.state().incarnation), (1, 1));
    assert_eq!(held(&mut wake), (true, 1));
}

#[test]
fn each_session_is_a_later_incarnation_that_starts_released() {
    let tree = Tree::with(&[(0, None, false), (1, Some(0), false)]);
    let mut wake = Holders::default();
    wake.open();
    assert!(wake.is_cold());
    wake.observe(slot(1), 1, true, |s| tree.judge(s));
    held(&mut wake);
    assert_eq!(
        wake.state(),
        Wakelock {
            incarnation: 1,
            revision: 1,
            held: true
        }
    );
    wake.open();
    assert_eq!(
        wake.state(),
        Wakelock {
            incarnation: 2,
            revision: 0,
            held: false
        }
    );
    wake.observe(slot(1), 1, true, |s| tree.judge(s));
    held(&mut wake);
    wake.close();
    assert_eq!(
        wake.state(),
        Wakelock {
            incarnation: 2,
            revision: 2,
            held: false
        }
    );
}

#[test]
fn a_holder_no_longer_mounted_holds_nothing() {
    let tree = Tree::with(&[(0, None, false)]);
    let mut wake = Holders::default();
    wake.observe(slot(7), 1, true, |s| tree.judge(s));
    assert_eq!(held(&mut wake), (false, 0));
    assert_eq!(wake.len(), 0);
}

/// The engine's holders, read through the question a hostless test asks.
#[cfg(all(
    feature = "development",
    not(exact_core_no_std),
    not(exact_core_product)
))]
mod engine {
    use crate::screen_tests::App;
    use exact_engine_api::{Answered, Engine, Event, Question, Verdict, Wakelock};

    impl App {
        fn wake(&mut self) -> Wakelock {
            match self.engine.sync(Question::Wakelock) {
                Ok(Answered::Wakelock(state)) => state,
                other => panic!("{other:?}"),
            }
        }

        fn held(&mut self) -> (bool, u64) {
            let state = self.wake();
            (state.held, state.revision)
        }
    }

    const PLAYERS: &str = r#"component App
  state a = false
  state b = false
  state shown = true
  state label = "x"
  state word = "none"
  action first
    a = !a
  action second
    b = !b
  action hide
    shown = !shown
  action rename
    label = label + "y"
  action garble
    word = "Screen"
  action screen
    word = "screen"
  view
    column
      button "First" press=first testId="first"
      button "Second" press=second testId="second"
      button "Hide" press=hide testId="hide"
      button "Rename" press=rename testId="rename"
      button "Garble" press=garble testId="garble"
      button "Screen" press=screen testId="screen"
      text label testId="label"
      column display=(shown ? "flex" : "none")
        column wakelock=(a ? "screen" : "none")
          text "first"
        if b
          column wakelock="screen"
            text "second"
      column wakelock=word
        text "word"
"#;

    #[test]
    fn the_second_holder_keeps_the_screen_awake_after_the_first_closes() {
        let mut app = App::new(PLAYERS);
        assert_eq!(app.held(), (false, 0));
        app.press("first");
        assert_eq!(app.held(), (true, 1));
        app.press("second");
        assert_eq!(app.held(), (true, 1));
        app.press("first");
        assert_eq!(app.held(), (true, 1), "the mounted second holder holds");
        app.press("second");
        assert_eq!(app.held(), (false, 2), "the unmounted row withdraws");
    }

    #[test]
    fn a_hidden_parent_withdraws_both_holders_and_showing_it_restores_them() {
        let mut app = App::new(PLAYERS);
        app.press("first");
        app.press("second");
        assert_eq!(app.held(), (true, 1));
        app.press("hide");
        assert_eq!(app.held(), (false, 2));
        app.press("hide");
        assert_eq!(app.held(), (true, 3));
    }

    #[test]
    fn an_unrelated_text_edit_judges_no_holder() {
        let mut app = App::new(PLAYERS);
        app.press("first");
        app.press("second");
        app.wake();
        let visits = app.engine.wake_visits();
        for _ in 0..3 {
            app.press("rename");
            assert_eq!(app.held(), (true, 1));
        }
        assert_eq!(app.engine.wake_visits(), visits);
    }

    #[test]
    fn a_computed_word_outside_the_grammar_holds_nothing() {
        let mut app = App::new(PLAYERS);
        app.press("garble");
        assert_eq!(app.held(), (false, 0));
        app.press("screen");
        assert_eq!(app.held(), (true, 1));
        app.press("garble");
        assert_eq!(app.held(), (false, 2));
    }

    #[test]
    fn the_revision_path_publishes_the_same_result_the_question_reads() {
        let mut app = App::new(PLAYERS);
        app.press("first");
        app.present();
        assert_eq!(app.engine.wakelock(), app.wake());
        assert!(app.engine.wakelock().held);
    }

    #[test]
    fn a_refused_turn_keeps_the_holders_and_the_result() {
        // The action asks for a grid past the solver's track limit, so its turn is refused
        // with the holder it would have made.
        let mut app = App::new(
            r#"component App
  state a = false
  state rows = 1
  action both
    a = true
    rows = 4097
  view
    view
      button "Both" press=both testId="both"
      view wakelock=(a ? "screen" : "none")
        text "player"
      view display="grid" width=101
        for r in range(rows) key=r
          view height=1
"#,
        );
        assert_eq!(app.held(), (false, 0));
        let visits = app.engine.wake_visits();
        let node = app.node("both");
        assert_ne!(app.post(Event::Press { node }), Verdict::Accepted);
        assert_eq!(app.held(), (false, 0));
        assert_eq!(app.engine.wake_visits(), visits);
    }

    #[test]
    fn a_route_the_stack_keeps_under_its_top_holds_nothing() {
        let mut app = App::new(
            r#"routes nav
  tab home "/"
    item "/item/:id"
  notfound
component App
  action open
    nav = push(nav, "/item/1")
  view
    main navigationKey=`${top(nav).id}`
      button press=open testId="open"
        text "open"
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          column navigationKey=`${e.id}`
            if e.name == "home"
              column wakelock="screen" testId="player"
                text "playing"
"#,
        );
        app.present();
        assert_eq!(app.held(), (true, 1));
        app.press("open");
        app.present();
        assert!(app.node("player") > 0, "the kept route stays mounted");
        assert_eq!(app.held(), (false, 2));
        assert_eq!(app.post(Event::Back), Verdict::Accepted);
        app.present();
        assert_eq!(app.held(), (true, 3));
    }

    #[test]
    fn a_push_in_another_outlet_keeps_the_visible_player_awake() {
        let mut app = App::new(
            r#"routes nav
  home "/"
    item "/item"
component App
  action open
    nav = push(nav, "/item")
  view
    main
      for e in stack(nav) key=e.id
        column navigationBack=""
          column navigationKey=`${e.id}`
            if e.name == "home"
              column wakelock="screen"
                button "Open" press=open testId="open"
            else
              text "Item"
"#,
        );
        assert_eq!(app.held(), (true, 1));
        let open = app.node("open");
        assert_eq!(app.post(Event::Press { node: open }), Verdict::Accepted);
        assert_eq!(
            app.held(),
            (true, 1),
            "the committed push precedes its scene"
        );
        app.present();
        let entries = &app.engine.view.last.as_ref().unwrap().tables.sides.entries;
        let outlets: std::collections::BTreeSet<_> =
            entries.values().map(|(entry, _)| entry.outlet).collect();
        assert_eq!(outlets.len(), 2);
        assert!(!outlets.contains(&0));
        assert_eq!(app.held(), (true, 1), "each outlet shows its own top");
    }

    /// A change of the column alone publishes no revision, and its undoing leaves the delta,
    /// which is measured from the published scene; the result still follows both.
    #[test]
    fn a_change_the_scene_does_not_show_is_followed_when_undone() {
        let mut app = App::new(PLAYERS);
        for (held, revision) in [(true, 1), (false, 2), (true, 3)] {
            let node = app.node("first");
            assert_eq!(app.post(Event::Press { node }), Verdict::Accepted);
            assert_eq!(app.held(), (held, revision));
        }
    }

    /// Review finding: a parent that hides and asks in the same turn leaves its child
    /// holding nothing.
    #[test]
    fn a_parent_that_hides_and_asks_releases_the_child_under_it() {
        let mut app = App::new(
            r#"component App
  state visible = true
  action toggle
    visible = !visible
  view
    column
      button "Toggle" press=toggle testId="toggle"
      column display=(visible ? "flex" : "none") wakelock=(visible ? "none" : "screen")
        column wakelock="screen"
          text "child"
"#,
        );
        assert_eq!(app.held(), (true, 1));
        app.press("toggle");
        assert_eq!(app.held(), (false, 2));
        app.press("toggle");
        assert_eq!(app.held(), (true, 3));
    }

    /// A sheet leaves the route under it shown, so its player keeps holding.
    #[test]
    fn a_sheet_over_the_route_keeps_its_player_holding() {
        let mut app = App::new(
            r#"routes nav
  home "/"
    edit "/edit" modal detents="medium"
component App
  action present
    nav = push(nav, "/edit")
  action dismiss
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="dismiss" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            column wakelock="screen"
              button "Open" press=present testId="open"
        else
          column navigationKey=`${e.id}` position="absolute" inset=0
            button "Close" press=dismiss testId="close"
"#,
        );
        assert_eq!(app.held(), (true, 1));
        app.press("open");
        assert_eq!(app.held(), (true, 1), "the sheet leaves the player shown");
        app.press("close");
        assert_eq!(app.held(), (true, 1));
    }

    /// A dialog that is not open is not displayed: its player holds only while it is open.
    #[test]
    fn a_closed_dialog_holds_nothing() {
        let mut app = App::new(
            r#"component App
  action show
    showModal("player")
  action hide
    close("player")
  view
    column
      button "Show" press=show testId="show"
      dialog id="player"
        column wakelock="screen"
          button "Hide" press=hide testId="hide"
          text "playing"
"#,
        );
        assert_eq!(app.held(), (false, 0));
        app.press("show");
        assert_eq!(app.held(), (true, 1));
        app.press("hide");
        assert_eq!(app.held(), (false, 2));
    }

    const TABS: &str = r#"routes nav
  tab home "/"
    item "/item/:id"
  tab other "/other"
  notfound
component App
  action open
    nav = go(nav, "/other")
  action home
    nav = go(nav, "/")
  view
    main navigationKey=`${top(nav).id}`
      button press=open testId="open"
        text "open"
      button "Home" press=home testId="home"
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          column navigationKey=`${e.id}`
            if e.name == "home"
              column wakelock="screen" testId="player"
                text "playing"
"#;

    /// Only the selected tab's player holds, whichever tab was selected first.
    #[test]
    fn only_the_selected_tab_holds() {
        let mut app = App::new(TABS);
        assert_eq!(app.held(), (true, 1));
        app.press("open");
        assert_eq!(app.held(), (false, 2), "the other tab is selected");
        app.press("home");
        assert_eq!(app.held(), (true, 3));
    }

    /// A native host numbers each entry within its own stack, and leaves an inactive tab's
    /// at 0; which entries are hidden must follow the router's tabs all the same.
    #[test]
    fn a_native_stack_order_hides_only_the_tabs_not_selected() {
        let mut app = App::new(TABS);
        for selected in ["other", "home"] {
            app.press(if selected == "other" { "open" } else { "home" });
            let (routes, value) = app.engine.session.as_ref().unwrap().route().unwrap();
            let router = routes.router(value).unwrap();
            let entries = &mut app.engine.view.last.as_mut().unwrap().tables.sides.entries;
            let mut expected = std::collections::BTreeSet::new();
            for tab in &router.tabs {
                for (order, visit) in tab.stack.iter().enumerate() {
                    let (entry, _) = entries.get_mut(&visit.id).unwrap();
                    let on = tab.name == router.tab;
                    entry.order = if on { order as u32 } else { 0 };
                    if !on {
                        expected.insert(visit.id);
                    }
                }
            }
            assert_eq!(app.engine.hidden_entries(), expected, "{selected}");
        }
    }

    /// A page pushed inside a sheet covers the sheet's own stack, not the page under it.
    #[test]
    fn a_page_pushed_inside_a_sheet_keeps_the_page_under_it_holding() {
        let mut app = App::new(
            r#"routes nav
  home "/"
    edit "/edit" modal detents="medium"
      detail "/edit/detail"
component App
  action detail
    nav = push(nav, "/edit/detail")
  action present
    nav = push(nav, "/edit")
  action dismiss
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="dismiss" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            column wakelock="screen"
              button "Open" press=present testId="open"
        else
          column navigationKey=`${e.id}` position="absolute" inset=0
            if e.name == "edit"
              button "Detail" press=detail testId="detail"
            else
              button "Close" press=dismiss testId="close"
"#,
        );
        assert_eq!(app.held(), (true, 1));
        app.press("open");
        app.press("detail");
        assert_eq!(
            app.held(),
            (true, 1),
            "the sheet's push leaves the player shown"
        );
        app.press("close");
        assert_eq!(app.held(), (true, 1));
    }

    /// A revision published whole keeps the open dialogs it judged with: the next idle take
    /// judges no holder, and closing the dialog releases.
    #[test]
    fn a_whole_revision_keeps_the_open_dialogs() {
        let mut app = App::new(
            r#"component App
  state label = "A"
  action show
    showModal("player")
  action rename
    label = label + "B"
  action hide
    close("player")
  view
    column
      button "Show" press=show testId="show"
      text label
      dialog id="player"
        column
          button "Hide" press=hide testId="hide"
          button "Rename" press=rename testId="rename"
          for i in range(3) key=i
            column wakelock="screen" height=1
"#,
        );
        app.press("show");
        assert_eq!(app.held(), (true, 1));
        let node = app.node("rename");
        assert_eq!(app.post(Event::Press { node }), Verdict::Accepted);
        app.refuse();
        app.present();
        let visits = app.engine.wake_visits();
        app.present();
        assert_eq!(app.held(), (true, 1));
        assert_eq!(
            app.engine.wake_visits(),
            visits,
            "an idle take judged a holder"
        );
        app.press("hide");
        assert_eq!(app.held(), (false, 2));
    }

    #[test]
    fn a_plan_without_wakelock_answers_released() {
        let mut app = App::new("component App\n  view\n    text \"hello\"\n");
        let state = app.wake();
        assert_eq!((state.revision, state.held), (0, false));
        assert_eq!(app.engine.wake_visits(), 0);
    }
}
