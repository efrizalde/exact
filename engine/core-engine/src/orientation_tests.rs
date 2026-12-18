//! Hostless traces for LLP 1172.008.001 D3.
use super::*;
use crate::screen_tests::App;
use exact_engine_api::{Engine, Event, Verdict};

impl App {
    fn observe(&mut self, bit: u8) -> Orientation {
        self.engine.observe_orientation(ALL, ALL, 1, bit).unwrap()
    }

    fn mask(&self) -> u8 {
        self.engine.orientationlock().mask
    }

    fn reports(&self, fragment: &str) -> usize {
        self.engine
            .session
            .as_ref()
            .unwrap()
            .journal()
            .iter()
            .filter(|line| line.contains(fragment))
            .count()
    }
}

#[test]
fn feedback_before_open_bounds_the_first_commit_and_avoids_a_pending_report() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.contract");
    std::fs::write(&path, PLAYER).unwrap();
    let mut engine = crate::CoreEngine::from_app(&path, 1).unwrap();
    assert!(engine.observe_orientation(12, 13, 1, 4).is_none());
    engine.open("/").unwrap();
    let first = engine.orientationlock();
    assert_eq!(first.mask, 4);
    assert_eq!(first.revision, 1);
    assert!(engine.session.as_ref().unwrap().journal().is_empty());
    assert_eq!(engine.observe_orientation(12, 13, 1, 8), Some(first));
}

#[test]
fn every_word_narrows_the_manifest_and_platform_intersection() {
    for (word, expected) in [
        ("none", 15),
        ("any", 15),
        ("portrait", 3),
        ("landscape", 12),
        ("portrait-primary", 1),
        ("portrait-secondary", 2),
        ("landscape-primary", 4),
        ("landscape-secondary", 8),
        ("natural", 4),
        ("current", 2),
    ] {
        let mut app = App::new(&format!(
            "component App\n  view\n    column orientationlock=\"{word}\"\n      text \"a\"\n"
        ));
        for base in 1..=ALL {
            let mask = app
                .engine
                .observe_orientation(base | 1, base | 2, 4, 2)
                .unwrap()
                .mask;
            let narrowed = expected & base;
            assert_eq!(
                mask,
                if narrowed == 0 { base } else { narrowed },
                "{word} base={base}"
            );
            assert_eq!(mask & !base, 0);
        }
        if word == "natural" {
            let conflicts = app.reports("orientationlock conflict");
            for bit in [1, 2, 8, 4] {
                let next = app.engine.observe_orientation(ALL, ALL, bit, 2).unwrap();
                assert_eq!(next.mask, bit);
                assert_eq!(app.reports("orientationlock conflict"), conflicts);
            }
        }
        let before = app.engine.orientationlock();
        for bad in [(1, 2, 1, 0), (15, 15, 3, 0), (15, 15, 1, 12)] {
            assert!(app
                .engine
                .observe_orientation(bad.0, bad.1, bad.2, bad.3)
                .is_none());
            assert_eq!(app.engine.orientationlock(), before);
        }
    }
}

const PLAYER: &str = r#"component App
  state mode = "current"
  state label = "a"
  state shown = true
  state mounted = true
  action toggle
    mode = (mode == "current" ? "none" : "current")
  action bad
    mode = "diagonal"
  action rename
    label = label + "b"
  action hide
    shown = !shown
  action recycle
    mounted = !mounted
  view
    column
      button "Toggle" press=toggle testId="toggle"
      button "Invalid" press=bad testId="bad"
      button "Rename" press=rename testId="rename"
      button "Hide" press=hide testId="hide"
      button "Recycle" press=recycle testId="recycle"
      text label
      column display=(shown ? "flex" : "none")
        if mounted
          column orientationlock=mode
            text "playing"
"#;

#[test]
fn late_feedback_preserves_other_constraints_and_a_whole_revision_keeps_the_latch() {
    let mut app =
        App::new(&PLAYER.replace("    column\n", "    column orientationlock=\"landscape\"\n"));
    assert_eq!(app.mask(), 12);
    assert_eq!(app.reports("orientationlock pending at site"), 1);
    let first = app.observe(4);
    assert_eq!(first.mask, 4);
    for bit in [8, 2, 0, 1, 8] {
        assert_eq!(app.observe(bit), first);
    }
    let visits = app.engine.orientation.visits;
    for _ in 0..3 {
        app.press("rename");
        app.present();
    }
    assert_eq!(app.engine.orientation.visits, visits);
    let node = app.node("rename");
    assert_eq!(app.post(Event::Press { node }), Verdict::Accepted);
    app.refuse();
    app.present();
    assert_eq!(app.engine.orientationlock(), first);
    assert_eq!(app.reports("orientationlock pending at site"), 1);
    app.press("bad");
    assert_eq!(app.mask(), 12);
    assert_eq!(app.reports("invalid orientationlock"), 1);
}

#[cfg(debug_assertions)]
#[test]
fn an_idle_read_after_publication_skips_the_published_rows() {
    let mut app = App::new(PLAYER);
    let reads = |app: &App| {
        app.engine
            .session
            .as_ref()
            .unwrap()
            .core()
            .counters()
            .reader_row_reads
    };
    let before = reads(&app);
    app.engine.refresh_orientation();
    assert_eq!(reads(&app), before);
}

#[test]
fn each_eligible_interval_samples_once_even_when_the_host_skips_a_turn() {
    let mut app = App::new(PLAYER);
    assert_eq!(app.observe(1).mask, 1);
    for (button, bit) in [("toggle", 4), ("hide", 8), ("recycle", 2)] {
        let node = app.node(button);
        assert_eq!(app.post(Event::Press { node }), Verdict::Accepted);
        assert_eq!(app.observe(bit).mask, ALL);
        assert_eq!(app.post(Event::Press { node }), Verdict::Accepted);
        app.present();
        assert_eq!(app.mask(), bit);
    }
    let before = app.engine.orientationlock();
    app.observe(8);
    app.engine.open("/").unwrap();
    app.present();
    assert_eq!(app.engine.orientationlock(), before);
    while !app.engine.retire_step() {}
    assert_eq!(app.mask(), ALL);
    app.engine.orientation.open();
    assert!(app.engine.orientationlock().incarnation > before.incarnation);
    assert_eq!(app.engine.orientationlock().revision, 0);
}

#[test]
fn a_viewport_change_can_withdraw_current_between_publications() {
    let mut app = App::new(
        r#"type Window = { width: number }
component App:
  resource vp = exactViewport() as shape Window
  view:
    column orientationlock=(vp.width < 500 ? "current" : "none")
      text "video"
"#,
    );
    assert_eq!(app.observe(1).mask, 1);
    let initial = app.engine.viewport_sample();
    let mut wide = initial;
    wide.width = 600.;
    assert_eq!(app.engine.resize_with_sample(wide), Verdict::Accepted);
    assert_eq!(app.observe(4).mask, ALL);
    assert_eq!(app.engine.resize_with_sample(initial), Verdict::Accepted);
    app.present();
    assert_eq!(app.mask(), 4);
}

#[test]
fn a_recycled_mount_cannot_inherit_a_latch() {
    let mut app = App::new(PLAYER);
    app.observe(1);
    app.observe(4);
    let holders = &mut app.engine.orientation;
    let id = *holders.holders.keys().next().unwrap();
    let old = holders.remove(id).unwrap();
    let fresh = Holder {
        mount: old.mount + 1,
        site: old.site,
        request: Request::Current,
        active: Activation::Pending,
        chain: Vec::new(),
    };
    let mut lines = Vec::new();
    holders.activate(id, fresh, Some(old), &mut lines);
    holders.commit(&mut lines);
    assert_eq!(app.mask(), 4);
}

#[test]
fn a_refused_action_keeps_the_holder_and_its_latched_direction() {
    let mut app = App::new(
        r#"component App
  state word = "current"
  state rows = 1
  action fail
    word = "none"
    rows = 4097
  view
    view
      button "Fail" press=fail testId="fail"
      view orientationlock=word
        text "video"
      view display="grid" width=101
        for r in range(rows) key=r
          view height=1
"#,
    );
    let first = app.observe(4);
    app.observe(8);
    let node = app.node("fail");
    assert_ne!(app.post(Event::Press { node }), Verdict::Accepted);
    app.present();
    assert_eq!(app.observe(1), first);
    assert_eq!(first.mask, 4);
    assert_eq!(app.engine.orientation.holders.len(), 1);
}

#[test]
fn a_kept_route_latches_again_when_restored() {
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
      button "Open" press=open testId="open"
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          column navigationKey=`${e.id}`
            if e.name == "home"
              column orientationlock="current" testId="player"
                text "playing"
"#,
    );
    assert_eq!(app.observe(1).mask, 1);
    app.press("open");
    assert!(app.node("player") > 0);
    assert_eq!(app.observe(4).mask, ALL);
    assert_eq!(app.post(Event::Back), Verdict::Accepted);
    app.present();
    assert_eq!(app.mask(), 4);
}

#[test]
fn a_composed_dialog_excludes_its_nested_request_once_per_activation() {
    let mut app = App::new(
        r#"component App:
  action show:
    showModal("box")
  action hide:
    close("box")
  view:
    column orientationlock="portrait":
      button "Open" press=show testId="show"
      button "Close" press=hide testId="hide"
      dialog id="box":
        column:
          Player()
component Player:
  view:
    column orientationlock="landscape":
      text "video"
"#,
    );
    for n in 1..=2 {
        app.press("show");
        app.present();
        assert_eq!(app.mask(), 3);
        assert_eq!(app.reports("inside a dialog or popover"), n);
        app.press("hide");
    }
    assert_eq!(app.reports("conflict"), 0);
}

#[test]
fn a_composed_popover_never_constrains_its_screen() {
    let mut app = App::new(
        r#"component App:
  view:
    column orientationlock="landscape":
      column id="box" popover="auto":
        Player()
component Player:
  view:
    column orientationlock="portrait":
      text "video"
"#,
    );
    app.present();
    assert_eq!(app.mask(), 12);
    assert_eq!(app.reports("inside a dialog or popover"), 1);
    assert_eq!(app.reports("conflict"), 0);
}

#[test]
fn repeated_rows_keep_the_site_constraint_until_the_last_withdraws() {
    let mut holders = Holders {
        base: ALL,
        ..Holders::default()
    };
    let mut lines = Vec::new();
    for (add, expected) in [(true, 12), (true, 12), (false, 12), (false, ALL)] {
        holders.count(1, 12, add);
        holders.commit(&mut lines);
        assert_eq!(holders.state.mask, expected);
        assert_eq!(holders.constraints.contains_key(&(1, 12)), expected != ALL);
    }
    assert!(lines.is_empty());
}

#[test]
fn distinct_conflicts_fall_back_to_base_in_either_mount_order_and_recover_on_removal() {
    for (a, b, survivor) in [("portrait", "landscape", 1), ("landscape", "portrait", 12)] {
        let mut app = App::new(&format!(
            r#"component App
  state on = true
  action toggle
    on = !on
  view
    column
      button "Toggle" press=toggle testId="toggle"
      column orientationlock="{a}"
        text "one"
      if on
        column orientationlock="{b}"
          text "two"
"#
        ));
        let base = 13;
        assert_eq!(
            app.engine
                .observe_orientation(base, ALL, 1, 4)
                .unwrap()
                .mask,
            base
        );
        let reports = app.reports("orientationlock conflict");
        assert_eq!(reports, 1);
        for _ in 0..2 {
            app.press("toggle");
            assert_eq!(app.mask(), survivor);
            app.press("toggle");
            assert_eq!(app.mask(), base);
            assert_eq!(app.reports("orientationlock conflict"), reports);
        }
    }
}
