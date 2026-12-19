use super::*;

#[test]
#[ignore = "checks incremental placement in a native AppKit window"]
fn repainting_a_mounted_container_leaves_its_children_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("app.contract"),
        r##"component Panel:
  state shifted = false
  state tinted = false
  state count = 100
  action shift:
    shifted = true
  action tint:
    tinted = !tinted
  action expand:
    count = 800
  view:
    column width=320 height=900:
      button testId="expand" press=expand:
        text "More"
      button testId="tint" press=tint:
        text (tinted ? "Reset" : "Color")
      button testId="shift" press=shift:
        text (shifted ? "Moved" : "Move")
      column width=300 height=800 margin-left=(shifted ? 1 : 0) background-color=(tinted ? "#234567" : "#e1e1e1"):
        for i in range(count) key=i:
          box width=120 height=1 background-color="#555555"
"##,
    )
    .unwrap();
    let output = workspace_root().join("target/macos-container-paint");
    let app = build_app(root, &release_in(output)).unwrap();
    let mut work = Vec::new();
    for (script, rows, caption) in [
        ("press:tint", 100, "Reset"),
        ("press:expand;press:tint", 800, "Reset"),
        ("press:shift", 100, "Moved"),
        ("press:expand;press:shift", 800, "Moved"),
    ] {
        let report =
            run_with_probe_and_script(&app.executable, &root.join("paint.json"), Some(script));
        assert!(probe_texts(&report).contains(&caption));
        assert!(report["view_count"].as_u64().unwrap() >= rows);
        work.push(report["last_apply_placements"].as_u64().unwrap());
    }
    assert_eq!(
        work,
        [2, 2, 2, 2],
        "only the button and the panel need placement"
    );
}

#[test]
#[ignore = "checks a moving document in an AppKit window"]
fn a_scroll_column_moves_its_rows_together() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("app.contract"),
        r##"component Document:
  state shifted = false
  state count = 100
  state extra = false
  state hit = false
  action point(over: bool):
    hit = over
  action shift:
    shifted = !shifted
  action expand:
    count = 800
  action toggle:
    extra = !extra
  view:
    column width=390 height=620:
      button testId="expand" press=expand:
        text "More"
      button testId="shift" press=shift:
        text (shifted ? "Moved" : "Move")
      button testId="toggle" press=toggle:
        text (hit ? "Hit" : "Toggle")
      scroll width=390 height=420 box-sizing="border-box" padding-top=(shifted ? 98 : 106):
        column width=390:
          button testId="first" width=120 height=44 hover=point press=toggle:
            text "First"
          for i in range(count) key=i:
            box width=120 height=44 background-color="#555555"
        if extra:
          box height=20
"##,
    )
    .unwrap();
    let output = workspace_root().join("target/macos-scroll-column");
    let app = build_app(root, &release_in(output)).unwrap();
    for (steps, rows) in [
        ("press:shift", 100),
        ("press:expand;press:shift", 800),
        ("press:toggle;press:toggle;press:shift", 100),
    ] {
        let report =
            run_with_probe_and_script(&app.executable, &root.join("column.json"), Some(steps));
        assert!(probe_texts(&report).contains(&"Moved"));
        assert!(report["view_count"].as_u64().unwrap() >= rows);
        assert_eq!(report["last_apply_placements"], 3, "{steps}");
    }
    let mut views = vec![];
    for steps in [
        "press:shift;hover:first",
        "press:toggle;press:shift;hover:first",
        "press:toggle;press:toggle;press:shift;hover:first",
    ] {
        let report =
            run_with_probe_and_script(&app.executable, &root.join("hit.json"), Some(steps));
        assert!(probe_texts(&report).contains(&"Hit"), "{steps}");
        views.push(report["view_count"].as_u64().unwrap());
    }
    assert_eq!(views[0], views[1] + 1);
    assert_eq!(views[0], views[2]);
}

#[test]
#[ignore = "checks direct rows against the native clip in AppKit"]
fn flat_rows_share_the_document_translation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("app.contract"),
        r##"component Rows:
  state shifted = false
  state left = false
  state count = 100
  state hit = false
  action point(over: bool):
    hit = over
  action shift:
    shifted = !shifted
  action swap:
    left = !left
  action expand:
    count = 800
  view:
    column width=390 height=620:
      button testId="expand" press=expand:
        text (hit ? "Hit" : "More")
      button testId="shift" press=shift:
        text (shifted ? "Moved" : "Move")
      button testId="swap" press=swap:
        text (left ? "Left" : "Right")
      scroll testId="rows" width=390 height=420 box-sizing="border-box" padding-top=(shifted ? 98 : 106) padding-left=(left ? 84 : 0) padding-right=(left ? 0 : 84):
        button testId="first" width=120 height=44 hover=point press=shift:
          text "First"
        text "Measured row"
        for i in range(count) key=i:
          box width=120 height=44 background-color="#555555"
"##,
    )
    .unwrap();
    let output = workspace_root().join("target/macos-flat-rows");
    let app = build_app(root, &release_in(output)).unwrap();
    let run =
        |steps| run_with_probe_and_script(&app.executable, &root.join("rows.json"), Some(steps));
    for (steps, rows, label) in [
        ("press:shift", 100, "Moved"),
        ("press:expand;press:shift", 800, "Moved"),
        ("press:swap", 100, "Left"),
        ("press:expand;press:swap", 800, "Left"),
    ] {
        let report = run(steps);
        assert!(probe_texts(&report).contains(&label));
        assert!(report["view_count"].as_u64().unwrap() >= rows);
        assert_eq!(report["last_apply_placements"], 2, "{steps}");
    }
    // The first button's centre moves from 128 to 120, across the clip edge.
    for (steps, hit) in [
        ("scroll:rows:124;scroll-settle:rows;hover:first", true),
        (
            "scroll:rows:124;scroll-settle:rows;press:shift;hover:first",
            false,
        ),
        (
            "press:shift;press:expand;scroll:rows:116;scroll-settle:rows;hover:first",
            true,
        ),
        (
            "press:shift;press:expand;press:shift;scroll:rows:124;scroll-settle:rows;hover:first",
            true,
        ),
    ] {
        assert_eq!(probe_texts(&run(steps)).contains(&"Hit"), hit, "{steps}");
    }
}

#[test]
#[ignore = "builds a wrapping row and hit-tests its buttons in AppKit"]
fn nested_buttons_survive_row_background_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("app.contract"),
        r##"component Buttons:
  state gray = true
  state hit = ""
  action flip:
    gray = !gray
  action clear(over: bool):
    gray = false
  action point(name: string, over: bool):
    hit = over ? name : hit
  view:
    column width=300 height=300 background-color="#ffffff":
      row width=270 height=120 flex-wrap="wrap" background-color=(gray ? "#888888" : "transparent"):
        column width=100 height=100:
          button testId="a" hover=point("A") press=flip width=100 height=100 background-color="#ff0000":
            text "A"
        button testId="b" hover=point("B") press=flip width=100 height=100 background-color="#0000ff":
          text "B"
      button testId="toggle" press=flip:
        text "Toggle"
      button testId="clear" hover=clear:
        text "Clear"
      text `${gray ? "gray" : "clear"}:${hit}`
"##,
    )
    .unwrap();
    let output = workspace_root().join("target/macos-nested-buttons");
    let app = build_app(root, &release_in(output)).unwrap();
    // Scene text survives a detached view. Hover goes through AppKit hit testing.
    let mut elapsed = Vec::new();
    for (steps, expected) in [
        ("hover:a", "gray:A"),
        ("press:toggle;hover:b;hover:a", "clear:A"),
        ("press:toggle;press:toggle;hover:a", "gray:A"),
        ("hover:clear;hover:a;hover:b", "clear:B"),
        ("hover:clear;hover:a", "clear:A"),
    ] {
        let start = Instant::now();
        let probe = run_with_probe_and_script(&app.executable, &root.join("hit.json"), Some(steps));
        elapsed.push(start.elapsed());
        let texts = probe_texts(&probe);
        assert!(texts.contains(&expected), "{steps}: {texts:?}");
    }
    // A background launch without a console login could spend ten seconds
    // waiting for text services before processing a single hover.
    elapsed.sort_unstable();
    assert!(
        elapsed[elapsed.len() / 2] < Duration::from_secs(5),
        "background reports stalled: {elapsed:?}"
    );
    let resized = run_with_probe_and_script(
        &app.executable,
        &root.join("resize.json"),
        Some("resize:811:913;wait:40;hover:a"),
    );
    assert_eq!(resized["window_width"], 811);
    assert_eq!(resized["window_height"], 913);
    assert!(probe_texts(&resized).contains(&"gray:A"));
}

#[test]
#[ignore = "builds a signed AppKit window and renders its native symbol captions"]
fn appkit_symbol_captions_follow_state_and_appearance() {
    caption_window(
        "macos-button-window",
        r#"routes nav:
  map "/"
"#,
        r#"main navigationKey=`${top(nav).id}` navigationBack="back":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` width="100%" padding=24 gap=12:"#,
    );
}

#[test]
#[ignore = "drives a button-owned conditional in a signed AppKit window"]
fn appkit_symbol_captions_without_navigation() {
    caption_window(
        "macos-button-plain",
        "",
        r#"main:
      column width="100%":
        column width="100%" padding=24 gap=12:"#,
    );
}

fn caption_window(output: &str, routes: &str, root: &str) {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Captions","id":"org.example.captions"}}"#,
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        format!(r#"{routes}component App:
  state open = false
  derive completed = open ? ["hike"] : []
  action toggle:
    open = !open
  view:
    {root}
          button press=toggle testId="badge" aria-label=(open ? "Close" : "Badges") width=64 height=46:
            image (open ? "symbol:close" : "symbol:sf/hexagon.fill") font-size=19 font-weight=500
          button press=toggle testId="trail" width=180 height=48:
            image (open ? "symbol:sf/exact.unavailable" : "symbol:sf/map.fill") font-size=22 font-weight=700 -exact-tint-color="light-dark(#ff0055, #00ff55)"
            text "Trail" font-size=14 font-weight=400
          button press=toggle testId="park" width=180 height=48:
            text "Park" font-size=15
            if !open:
              image "symbol:sf/star.fill" font-size=18
          row gap=12:
            button appearance="auto" press=toggle testId="activity" aria-label="Hike" width=68 height=46:
              image "symbol:select-fill" font-size=24 -exact-symbol-rendering="palette" -exact-symbol-palette=(completed.includes("hike") ? "white -exact-system-indigo" : "white -exact-system-red")
            button press=toggle testId="auto":
              image "symbol:sf/map.fill" font-size=18
              text (open ? "Clear trail" : "Trail") font-size=14
            button press=toggle testId="computed":
              image `symbol:sf/${{open ? "" : "map.fill"}}` font-size=18
              text "Trail" font-size=14
            button press=toggle testId="title":
              text "Trail" font-size=14
            button press=toggle testId="narrow" width=55:
              image "symbol:sf/map.fill" font-size=18
              text "Trail" font-size=14
          row:
            image "symbol:select-fill" testId="standalone" width=40 height=40 -exact-symbol-rendering="palette" -exact-symbol-palette="white light-dark(red, blue)"
            button press=toggle testId="unavailable":
              image (open ? "symbol:sf/exact.unavailable" : "symbol:sf/map.fill") font-size=18
              text "Trail" font-size=14
          row:
            button press=toggle testId="large":
              text "Export High-Resolution Archive" font-size=22 font-weight=800
          row:
            button press=toggle testId="split":
              text (open ? "  " : "  Archive  ") font-size=12 font-weight=400 color="red"
              image "symbol:sf/tray" font-size=16
              text "  Mail  " font-size=21 font-weight=700 color="blue"
            button press=toggle testId="spelling" aria-label=(open ? "j\u{{30c}}" : "\u{{1f0}}"):
              text (open ? "j\u{{30c}}" : "\u{{1f0}}")
          row:
            button press=toggle testId="largeMissing":
              image "symbol:sf/exact.unavailable" font-size=14
              text "Export High-Resolution Archive" font-size=22 font-weight=800
          row:
            button press=toggle testId="largeBadge" aria-label="Mark complete":
              image "symbol:sf/checkmark.circle.fill" font-size=(open ? 14 : 44)
"#),
    )
    .unwrap();
    let out = workspace_root().join("target").join(output);
    let home = exercise_window(
        app.path(),
        &out,
        "Captions",
        include_str!("ButtonWindow.swift"),
        false,
    );
    for name in ["light.png", "dark.png", "open.png"] {
        fs::copy(home.path().join(name), out.join(name)).unwrap();
    }
}

#[test]
#[ignore = "drives symbol caption sizing through the off-main list window"]
fn appkit_symbol_captions_on_worker() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"ListFace","id":"org.example.listface"},"host":{"macos":{"workerEngine":true}}}"#,
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        r#"component App:
  state open = false
  state rows = range(100)
  state position = 0
  state count = 0
  state resting = 0
  action moved(x: number, y: number):
    position = y
  action settled(visit: number):
    count = count + visit
    resting = position
  action toggle:
    open = !open
  view:
    column width="100%":
      text `${position}:${resting}:${count}` testId="report"
      list virtualized=true width="100%" height=180 testId="rows" scroll=moved scrollend=settled(7) scrollbar-width=(open ? "none" : "thin"):
        for i in rows key=`r${i}`:
          row width="100%" height=40:
            button press=toggle testId=`button-${i}`:
              image "symbol:sf/map.fill" font-size=18
              text (open ? "  Clear " : "") font-size=16
              text (open ? " trail " : " Trail ") font-size=14
      scroll height=100 testId="other" scrollend=settled(11):
        view height=600 flex-shrink=0
"#,
    )
    .unwrap();
    let out = workspace_root().join("target/macos-list-button-window");
    let _home = exercise_window(
        app.path(),
        &out,
        "ListFace",
        include_str!("ListButtonWindow.swift"),
        false,
    );
}

#[test]
#[ignore = "checks two native scroll views across a direct scene acknowledgement"]
fn direct_jump_survives_another_scrollers_completion() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Jumps","id":"org.example.jumps"},"host":{"macos":{"workerEngine":false}}}"#,
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        r#"component App:
  state first = 0
  state ends = 0
  action moved(x: number, y: number):
    first = y
  action settled:
    ends = ends + 1
  view:
    column width="100%":
      text `${first}:${ends}` testId="report"
      scroll height=100 scroll=moved testId="first":
        view height=600 flex-shrink=0
      scroll height=100 scrollend=settled testId="second":
        view height=600 flex-shrink=0
"#,
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-direct-jumps"),
        "Jumps",
        r#"extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, !macCoreOffMain else { fatalError("missing direct session") }
    window.layoutIfNeeded()
    func id(_ name: String) -> UInt32 { host.testIds.first(where: { $0.value == name })!.key }
    let first = host.views[id("first")] as! SceneScrollView
    let second = host.views[id("second")] as! SceneScrollView
    let label = id("report")
    host.flushMacScrollReports()
    let revision = host.snapshot!.header.revision
    let center = NotificationCenter.default
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: second)
    first.contentView.scrollToPosition(CGPoint(x: 0, y: 64))
    second.contentView.scrollToPosition(CGPoint(x: 0, y: 135))
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: second)
    host.flushMacScrollReports()
    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    let report = host.snapshot!.text(label)
    guard host.snapshot!.header.revision > revision, report == "64:1" else {
      FileHandle.standardError.write(Data("lost jump: \(report), \(host.sessionError())".utf8))
      exit(1)
    }
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: first)
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: second)
    first.contentView.scrollToPosition(CGPoint(x: 0, y: 95))
    second.contentView.scrollToPosition(CGPoint(x: 0, y: 170))
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: second)
    host.flushMacScrollReports()
    let held = host.snapshot!.text(label)
    guard held == "95:2" else {
      FileHandle.standardError.write(Data("lost live position: \(held)".utf8))
      exit(1)
    }
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: first)
  }
}
"#,
        false,
    );
}

#[test]
#[ignore = "builds ARIA landmarks and widgets and reads their AppKit roles offscreen"]
fn desktop_aria_roles_present_their_appkit_roles_and_subroles() {
    let app = tempfile::tempdir().unwrap();
    let mut view = String::from(
        r##"component App:
  state shifted = false
  action shift:
    shifted = !shifted
  view:
    column width="100%":
      scroll testId="rows" width=320 height=200 box-sizing="border-box" padding-top=(shifted ? 98 : 106):
        button display="flex" press=shift testId="toggle" width=120 height=44:
          text (shifted ? "Less" : "More") width=100 height=24
        box width=120 height=400 background-color="#eee"
"##,
    );
    let roles = [
        "main",
        "navigation",
        "complementary",
        "search",
        "toolbar",
        "searchbox",
        "meter",
        "article",
        "note",
        "tooltip",
        "application",
        "code",
    ];
    // A painted box keeps its own AppKit view, so each role has one to read.
    let node = |indent: usize, kind: &str, role: &str, tail: &str| {
        let pad = " ".repeat(indent);
        format!("{pad}{kind} role=\"{role}\" aria-label=\"{role}\" testId=\"{role}\" background-color=\"#eee\"{tail}\n")
    };
    for role in roles {
        view.push_str(&node(6, "box", role, " height=4"));
    }
    view.push_str(&node(6, "column", "tree", ":"));
    view.push_str(&node(8, "box", "treeitem", " height=4"));
    view.push_str(&node(6, "column", "table", ":"));
    view.push_str(&node(8, "row", "row", ":"));
    view.push_str(&node(10, "box", "columnheader", " height=4"));
    view.push_str(&node(10, "box", "cell", " height=4"));
    fs::write(app.path().join("app.contract"), view).unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-desktop-roles"),
        "Roles",
        r#"extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("no window") }
    window.layoutIfNeeded()
    guard let id = host.testIds.first(where: { $0.value == "toggle" })?.key,
      let toggle = host.views[id] as? SceneControlView, let list = toggle.enclosingScrollView,
      let document = list.documentView
    else { fatalError("missing custom button in scroll view") }
    precondition(host.snapshot!.node(id)?.kind == SceneKind.pressable.rawValue)
    let local = toggle.frame
    let start = toggle.convert(toggle.bounds, to: list).minY
    precondition(toggle.accessibilityLabel() == "More")
    for (caption, dy) in [("Less", CGFloat(-8)), ("More", 0)] {
      precondition(toggle.accessibilityPerformPress())
      window.layoutIfNeeded()
      precondition(host.views[id] === toggle && host.snapshot!.name(id) == caption)
      precondition(toggle.frame == local && document.bounds.minY == -dy)
      precondition(toggle.convert(toggle.bounds, to: list).minY == start + dy)
      guard toggle.accessibilityLabel() == caption else {
        fatalError("expected " + caption + ", announced " + (toggle.accessibilityLabel() ?? "nil"))
      }
    }
    var reads = 0
    func named() -> Bool {
      reads += 1
      return false
    }
    precondition(mapAppKitRole(.button, pressable: true, named: named).0 == .button)
    precondition(reads == 0, "a button role must not request its caption")
    precondition(mapAppKitRole(.region, pressable: false, named: named).1 == nil && reads == 1)
    precondition(mapAppKitRole(.region, pressable: false).1?.rawValue == "AXLandmarkRegion")
    let expected: [(String, NSAccessibility.Role, String?)] = [
      ("main", .group, "AXLandmarkMain"), ("navigation", .group, "AXLandmarkNavigation"),
      ("complementary", .group, "AXLandmarkComplementary"), ("search", .group, "AXLandmarkSearch"),
      ("toolbar", .toolbar, nil), ("searchbox", .textField, "AXSearchField"),
      ("meter", .levelIndicator, "AXMeter"), ("article", .group, "AXDocumentArticle"),
      ("note", .group, "AXDocumentNote"), ("tooltip", .group, "AXUserInterfaceTooltip"),
      ("application", .group, "AXWebApplication"), ("code", .group, "AXCodeStyleGroup"),
      ("tree", .outline, nil), ("treeitem", .row, "AXOutlineRow"), ("table", .table, nil),
      ("row", .row, nil), ("columnheader", .cell, nil), ("cell", .cell, nil),
    ]
    for (name, role, subrole) in expected {
      guard let id = host.testIds.first(where: { $0.value == name })?.key, let view = host.views[id]
      else { fatalError("no view for \(name) \(host.sessionError())") }
      guard view.accessibilityRole() == role, view.accessibilitySubrole()?.rawValue == subrole,
        view.isAccessibilityElement(), view.accessibilityLabel() == name
      else {
        fatalError("\(name): \(String(describing: view.accessibilityRole())) \(String(describing: view.accessibilitySubrole()))")
      }
    }
  }
}
"#,
        false,
    );
}

#[test]
#[ignore = "mounts and retires native views in a release AppKit window"]
fn retired_scene_leaves_reuse_only_clean_views() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Leaves","id":"org.example.leaves"},"host":{"macos":{"workerEngine":false}}}"#,
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        include_str!("Leaves.contract"),
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-leaves"),
        "Leaves",
        include_str!("Leaves.swift"),
        false,
    );
}

#[test]
#[ignore = "sends clicks through a full-size AppKit window"]
fn painted_controls_in_the_title_bar_receive_clicks() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Title","id":"org.example.title"},"host":{"macos":{"workerEngine":false}}}"#,
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        r#"routes nav:
  home "/"
component App:
  state log = "-"
  action record(key: string):
    log = log + key
  view:
    main navigationKey=`${top(nav).id}` viewport-fit="cover" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0:
          row height=28 padding-left=120:
            box display="flex" role="button" testId="box" press=record("B") width=100 height=24 background-color="-exact-fill" align-items="center" justify-content="center":
              text "Box" testId="caption"
            button "Painted" press=record("P") testId="painted" appearance="none" width=100 height=24 disabled=(log == "-LBBP")
            box testId="ground" width=100 height=24 background-color="-exact-fill"
          button "Below" press=record("L") testId="below" margin-top=50
          text(log, testId="log")
"#,
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-title"),
        "Title",
        include_str!("TitleWindow.swift"),
        true,
    );
}

#[test]
#[ignore = "checks offscreen cold-mount RGBA, accessibility, and focus parity in AppKit"]
fn cold_mount_matches_reference_pixels_accessibility_and_focus() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"ColdMount","id":"org.example.coldmount"},"host":{"macos":{"workerEngine":false}}}"#,
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        include_str!("ColdMount.contract"),
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-cold-mount"),
        "ColdMount",
        include_str!("ColdMount.swift"),
        false,
    );
}
