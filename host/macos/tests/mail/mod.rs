//! Bounded mail workload for the production AppKit presenter (LLP 1252).
pub(super) mod clipboard;
mod load;
mod network;
mod retained;
mod store;

use super::*;
use exact_engine_api::Reply;
use exact_plan::Value;

fn fetch(store: &mut store::Store, split: usize, start: usize) -> Vec<Value> {
    let args = Value::list(vec![
        Value::Number(split as f64),
        Value::Number(start as f64),
    ]);
    let Reply::Called(Ok(bytes)) = store.call("mailWindow", &args.to_bytes()) else {
        panic!("mail window call failed")
    };
    let Value::List(rows) = Value::from_bytes(&bytes).unwrap() else {
        panic!()
    };
    rows.to_vec()
}

fn valid_page(rows: &[Value], first: usize) -> bool {
    rows.len() == 200
        && rows.iter().enumerate().all(|(i, row)| {
            let Value::Record(fields) = row else {
                return false;
            };
            fields.first() == Some(&Value::Number((first + i) as f64))
        })
}

#[test]
fn seeded_missing_reordered_and_stale_thread_windows_are_rejected() {
    let mut store = store::Store::open(PathBuf::new()).unwrap();
    let inbox = fetch(&mut store, 0, 0);
    assert!(valid_page(&inbox, 0));
    assert!(!valid_page(&inbox[..199], 0));
    let mut other = fetch(&mut store, 1, 49_800);
    assert!(valid_page(&other, 99_800));
    assert!(!valid_page(&other, 0));
    other.swap(0, 1);
    assert!(!valid_page(&other, 99_800));
}

#[test]
fn ibex_returns_the_same_bounded_pages_as_the_store() {
    if exact_js_ts_build::Tools::resolve().is_err() {
        return;
    }
    let app = workspace_root().join("host/macos/tests/mail");
    let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::copy(app.join("ibex.ts"), dir.path().join("app.ts")).unwrap();
    let config = exact_macos::MacosAppConfig::defaults_for("MailBench");
    let bytes = exact_macos::calls::compile(&plan, dir.path(), &config, false, true)
        .unwrap()
        .unwrap();
    let mut ibex =
        exact_js_ibex::IbexAppCarrier::from_bytes(&plan.encode(), bytes, Default::default())
            .unwrap();
    let mut store = store::Store::open(PathBuf::new()).unwrap();
    for (split, offset) in [(0, 0), (1, 49_800), (1, 0), (0, 49_800), (0, 0)] {
        let args = Value::list(vec![
            Value::Number(split as f64),
            Value::Number(offset as f64),
        ]);
        let (page, _) = ibex.invoke_bytes("mailWindow", &args.to_bytes()).unwrap();
        let expected = Value::list(fetch(&mut store, split, offset));
        assert!(
            Value::from_bytes(&page).unwrap() == expected,
            "stale or malformed page at {split}/{offset}"
        );
    }
}

#[test]
#[ignore = "builds and exercises an optimized AppKit mailbox on macOS"]
fn bounded_mail_on_appkit() {
    exercise_mail(false);
}

#[test]
#[ignore = "builds the same mailbox with an Ibex TypeScript provider"]
fn ibex_mail_on_appkit() {
    exercise_mail(true);
}

#[test]
#[ignore = "checks native text dimensions and face selection on macOS"]
fn list_fonts_on_appkit() {
    exercise_list_fonts(true);
}

#[test]
#[ignore = "checks native font layout with the worker disabled"]
fn list_fonts_on_main() {
    exercise_list_fonts(false);
}

fn exercise_list_fonts(worker: bool) {
    let ws = workspace_root();
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    fs::create_dir_all(dir.join("assets/fonts")).unwrap();
    fs::copy(
        ws.join("layout/corpus/data/flow-square.ttf"),
        dir.join("assets/fonts/square.ttf"),
    )
    .unwrap();
    fs::write(
        dir.join("app.contract"),
        r#"font "Tiles" = "assets/fonts/square.ttf"
component App
  state rows = range(80)
  view
    column width="100%" height="100%"
      row gap=4 align-items="start"
        text "One\u{d}Two" testId="normal"
        text "One\u{d}\nTwo" white-space="nowrap" testId="nowrap"
        text "One Two" testId="space"
        text "One \u{d}\n  Two" white-space="pre-line" testId="lines"
        text "One\u{d}\nTwo" white-space="pre-wrap" testId="wrap"
        text "One\nTwo" white-space="pre" testId="break"
        text "One\u{b}Two" testId="vertical"
        text "One\u{c}Two" testId="collapsed"
        text "One\u{c}Two" white-space="pre-wrap" testId="page"
        text "One\u{85}Two" testId="next"
        text "One\u{2028}Two" testId="line"
        text "One\u{2029}Two" testId="paragraph"
      list virtualized=true width="100%" height=200 testId="rows"
        for i in rows key=`r${i}`
          row width="100%" height=40 gap=8
            text "iiiii" font-family="Tiles" font-size=18 testId=`square-${i}`
            text "iiiii" font-family="Missing Face, Georgia, serif" font-size=18 font-weight=700 font-style="italic" testId=`serif-${i}`
            text "iiiii" font-family="Menlo" font-size=18 testId=`mono-${i}`
            text "iiiii" font-family="Missing Face, ui-monospace" font-size=18 testId=`fixed-${i}`
            text "Reminder" font-family="ui-rounded" font-size=18 font-weight=425 testId=`round-${i}`
            text "Incoming mail" font-family="ui-serif" font-size=21 font-weight=500 font-style="italic" testId=`book-${i}`
            text "1111111" font-family="Missing Face, system-ui" font-size=18 font-variant-numeric="tabular-nums" testId=`digits-${i}`
            text "ii0" font-family="Tiles, Menlo" font-size=18 testId=`fallback-${i}`
            text "Reminders" font-weight=425 font-size=13 testId=`system-${i}`
            text "Primary" font-family="Missing Face, system-ui" font-weight=550 font-style="italic" font-size=13 testId=`stack-${i}`
            text "\u{1f0}" font-family="Georgia" font-size=17 testId=`composed-${i}`
            text "j\u{30c}" font-family="Georgia" font-size=17 testId=`decomposed-${i}`
"#,
    ).unwrap();
    fs::write(
        dir.join("app.json"),
        serde_json::json!({
            "app":{"name":"ListFonts","id":"org.example.listfonts"},
            "host":{"macos":{"workerEngine":worker}}
        })
        .to_string(),
    )
    .unwrap();
    let out = if worker {
        "target/macos-list-fonts"
    } else {
        "target/macos-list-fonts-direct"
    };
    let fixture = include_str!("FontsWindow.swift");
    let _home = exercise_window(
        dir,
        &ws.join(out),
        "ListFonts",
        &format!("private let expectsWorker = {worker}\n{fixture}"),
        false,
    );
}

#[test]
#[ignore = "exercises scroll callbacks and pagination on the AppKit worker"]
fn scroll_actions_on_appkit() {
    exercise_scroll_actions(true);
}

#[test]
#[ignore = "checks the same callbacks with the worker disabled"]
fn scroll_actions_on_main() {
    exercise_scroll_actions(false);
}

fn exercise_scroll_actions(worker: bool) {
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    fs::write(
        dir.join("app.contract"),
        r#"component App
  state count = 80
  state older = 0
  state extra = 0
  action resizeRows
    extra = 18 - extra
  state inset = 0
  state landing = "-"
  state starts = 0
  state moves = 0
  state position = "-"
  state page = "-"
  state selected = 50
  state stage = 0
  action advance
    stage = stage + 1
  action step(keyName: string)
    let next = selected + (keyName == "j" ? 1 : -1)
    selected = next
    scrollIntoView("inbox", `r${next}`, block="nearest", behavior="instant")
  action started
    starts = starts + 1
    if older == 15
      older = older + 15
  action prepend
    older = older + 15
  action pad
    inset = inset == 48 ? 0 : inset + 24
  action more(batch: number)
    count = count + batch
  action moved(label: string, x: number, y: number, e: ScrollEvent)
    moves = moves + 1
    let here = `${label}:${x}:${y}:${e.firstVisibleKey ?? "-"}:${e.firstVisibleOffset}`
    position = here
    if older == 30 && landing == "-"
      landing = here
  action seek(rowId: string, place: number)
    if place == 0
      scrollIntoView("inbox", rowId, block="nearest", behavior="instant")
    if place == 1
      scrollIntoView("inbox", rowId, block="center")
    if place == 2
      scrollIntoView("inbox", rowId, block="end")
    if place == 3
      scrollIntoView("inbox", rowId, offset=9)
    if place == 4
      scrollIntoView("inbox", rowId, offset=-7)
  action reveal
    scrollIntoView("page-end", inline="end")
  action nudge
    scrollBy("strip", 200, 0)
    scrollBy("inbox", 0, -16)
    scrollBy("strip", -48, 0)
  action paged(x: number, y: number, e: ScrollEvent)
    page = `${x}:${y}:${e.scrollLeft}:${e.scrollWidth}:${e.clientWidth}`
  view
    column width="100%" height="100%" keydown=step
      text `${starts}:${count}:${moves}:${position}` testId="status"
      list id="inbox" virtualized=true listStyle="none" width=320 height=200 flex-shrink=0 box-sizing="border-box" padding-top=inset padding-bottom=(inset == 0 ? 0 : 72 - inset) scroll-padding-top=12 scroll-padding-bottom=28 estimated-item-height=40 testId="rows" reach-margin="40px" reachstart=started reachend=more(10) scroll=moved("row")
        for i in range(count + older) key=`r${i - older}`
          row width="100%" height=(i - older == 49 || i - older == 52 ? 40 + extra : 40)
            text `Row ${i - older}` testId=`item-${i - older}`
      text `${selected}` testId="selection"
      button "Earlier messages" press=prepend testId="prepend"
      text `${older}` testId="older"
      row
        text landing testId="landing"
        button "Resize rows" press=resizeRows testId="resize-rows"
        button "Adjust padding" press=pad testId="pad"
        text `${inset}` testId="inset"
        text position testId="reading"
      text page testId="page"
      scroll id="strip" width=240 height=60 border-radius=12 overflow-x="auto" overflow-y="hidden" scroll=paged testId="strip" scroll-padding-right=20
        row width=720 height=40 flex-shrink=0
          text "Pages" width=540
          column id="page-end" scroll-margin-right=8 width=40 height=40
      row
        button "End" press=seek("r65", 2) testId="end"
        button "Center" press=seek("r33", 1) testId="center"
        button "Visible" press=seek("r34", 0) testId="visible"
        button "Before" press=seek("r12", 0) testId="before"
        button "After" press=seek("r28", 0) testId="after"
        button "Anchor" press=seek("r50", 3) testId="anchor"
        button "Earlier" press=seek("r50", 4) testId="earlier"
        button "Missing" press=seek("absent", 2) testId="missing"
        button "Reveal" press=reveal testId="reveal"
        button "Nudge" press=nudge testId="nudge"
      scroll width=240 height=40 flex-shrink=0 display="flex" overflow-x="auto" overflow-y="auto" flex-direction=(stage == 1 ? "column" : "row") scroll=paged testId="inset-strip"
        -exact-scroll-content-inset="10px 84px 10px 16px"
        column width=220 height=40 flex-shrink=0
      button "Change targets" press=advance testId="advance"
      text `${stage}` testId="stage"
      scroll width=200 height=40 overflow-x="auto" overflow-y="hidden" scroll-snap-type=(stage == 3 ? "x proximity" : "x mandatory") testId="pages"
        row width=800 height=40 flex-shrink=0
          column width=200 height=40 scroll-snap-align="start"
          column width=200 height=40 scroll-snap-align=(stage == 0 ? "start" : "none")
          if stage < 2
            column width=200 height=40 scroll-snap-align="start"
          else
            column width=200 height=40
          column width=200 height=40 scroll-snap-align="start"
      scroll width=200 height=40 overflow-x="auto" overflow-y="hidden" scroll-snap-type="x mandatory" scroll-padding-left=(stage == 0 ? 0 : 5) scroll-padding-right=8 testId="other-pages"
        row width=800 height=40 flex-shrink=0
          column width=(stage == 0 ? 180 : 190) height=40
          column width=(stage == 3 ? 370 : 200) height=40 scroll-margin-left=3 scroll-margin-right=(stage == 2 ? 7 : 2) scroll-snap-align="start"
      scroll width=40 height=60 flex-shrink=0 scroll-snap-type=(stage == 3 ? "y proximity" : "y mandatory") scroll-padding-top="10%" scroll-padding-bottom=2 testId="chapters"
        -exact-scroll-content-inset="-6px 0px -2px"
        -exact-scroll-indicator-adjustment="none"
        column width=40 height=320 flex-shrink=0
          column height=140
          column height=20 scroll-margin-top=3 scroll-margin-bottom=-1 scroll-snap-align=(stage == 0 ? "start" : stage == 1 ? "center" : "end")
"#,
    ).unwrap();
    fs::write(
        dir.join("app.json"),
        serde_json::json!({
            "app":{"name":"ScrollActions","id":"org.example.scrollactions"},
            "host":{"macos":{"workerEngine":worker}}
        })
        .to_string(),
    )
    .unwrap();
    let out = if worker {
        "target/macos-scroll-actions"
    } else {
        "target/macos-scroll-actions-direct"
    };
    let fixture = include_str!("ScrollWindow.swift");
    let _home = exercise_window(
        dir,
        &workspace_root().join(out),
        "ScrollActions",
        &format!("private let expectsWorker = {worker}\n{fixture}"),
        false,
    );
}

#[test]
#[ignore = "exercises AppKit route changes, Back and toolbar insets on the worker"]
fn list_navigation_on_appkit() {
    exercise_list_navigation(true);
}

#[test]
#[ignore = "checks list navigation with the worker disabled"]
fn list_navigation_on_main() {
    exercise_list_navigation(false);
}

#[test]
#[ignore = "exercises AppKit list windows and sibling wakeups on the worker"]
fn list_windows_on_appkit() {
    exercise_list_fixture(
        true,
        "Windows",
        include_str!("windows.contract"),
        include_str!("WindowsWindow.swift"),
    );
}

#[test]
#[ignore = "checks list windows with the worker disabled"]
fn list_windows_on_main() {
    exercise_list_fixture(
        false,
        "Windows",
        include_str!("windows.contract"),
        include_str!("WindowsWindow.swift"),
    );
}

#[test]
#[ignore = "returns from a native dialog without the route sheet implementation"]
fn fullscreen_dialog_on_main() {
    exercise_list_fixture(
        false,
        "Fullscreen",
        include_str!("fullscreen.contract"),
        include_str!("FullscreenWindow.swift"),
    );
}

fn exercise_list_navigation(worker: bool) {
    exercise_list_fixture(
        worker,
        "Navigation",
        include_str!("navigation.contract"),
        include_str!("NavigationWindow.swift"),
    );
}

#[test]
#[ignore = "plays and retires bundled video in a worker list"]
fn list_video_on_appkit() {
    exercise_list_video(true);
}

#[test]
#[ignore = "plays and retires bundled video with the worker disabled"]
fn list_video_on_main() {
    exercise_list_video(false);
}

fn exercise_list_video(worker: bool) {
    exercise_list_fixture(
        worker,
        "Video",
        include_str!("video.contract"),
        include_str!("VideoWindow.swift"),
    );
}

#[test]
#[ignore = "exercises focus, blur and native field editing on the worker"]
fn list_fields_on_appkit() {
    exercise_fields(true);
}

#[test]
#[ignore = "checks the same AppKit editors with the worker disabled"]
fn list_fields_on_main() {
    exercise_fields(false);
}

#[test]
#[ignore = "edits a toolbar search on the worker"]
fn header_search_on_appkit() {
    exercise_search(true);
}

#[test]
#[ignore = "edits a toolbar search with the worker disabled"]
fn header_search_on_main() {
    exercise_search(false);
}

fn exercise_search(worker: bool) {
    exercise_list_fixture(
        worker,
        "Search",
        include_str!("search.contract"),
        include_str!("SearchWindow.swift"),
    );
}

#[test]
#[ignore = "moves an inspector between the detail split and a sheet"]
fn inspector_on_main() {
    exercise_inspector(false);
}

#[test]
#[ignore = "moves an inspector between the detail split and a sheet"]
fn inspector_on_worker() {
    exercise_inspector(true);
}

fn exercise_inspector(worker: bool) {
    // A hierarchy reader selects a different resize path from a plain window.
    let source = include_str!("inspector.contract");
    let plain = source
        .lines()
        .filter(|line| !line.contains("exactNativeChain(") && !line.contains("firstTop(chain)"))
        .collect::<Vec<_>>()
        .join("\n");
    let padded = source.replace(
        r#"list id="info-list" padding-bottom=(spacing == 2 ? 84 : 0)"#,
        r#"list id="info-list" padding-bottom="min(20px, var(--exact-safe-area-inset-bottom, 0px))""#,
    );
    for (contract, chain, pays) in [
        (source, true, false),
        (plain.as_str(), false, false),
        (padded.as_str(), true, true),
    ] {
        let window = include_str!("InspectorWindow.swift");
        exercise_list_fixture(
            worker,
            "Inspector",
            contract,
            &format!("private let checksChain = {chain}\nprivate let padded = {pays}\n{window}"),
        );
    }
}

#[test]
#[ignore = "compares nested sheets with the immediate presenter and document"]
fn nested_sheet_chain() {
    for worker in [false, true] {
        exercise_list_fixture(
            worker,
            "SheetChain",
            include_str!("sheet-chain.contract"),
            include_str!("SheetChain.swift"),
        );
    }
}

#[test]
#[ignore = "compares a viewport-only resource with a fixed-size AppKit content view"]
fn viewport_edges_without_fit_or_style_reads() {
    let source = r#"type Viewport = { safeAreaTop: number, safeAreaRight: number, safeAreaBottom: number, safeAreaLeft: number }
component App:
  resource vp = exactViewport() as shape Viewport
  state rows = range(80)
  view:
    column:
      text `${vp.safeAreaTop},${vp.safeAreaRight},${vp.safeAreaBottom},${vp.safeAreaLeft}` testId="edges"
      list virtualized=true listStyle="none" width=240 height=200 estimated-item-height=40:
        for i in rows key=`r${i}`:
          row height=40:
            text `Message ${i}`
"#;
    let nested = source.replace(
        "testId=\"edges\"",
        "testId=\"edges\" viewport-fit=\"cover\"",
    );
    for worker in [false, true] {
        for document in [source, nested.as_str()] {
            exercise_list_fixture(
                worker,
                "ViewportEdges",
                document,
                include_str!("ViewportEdges.swift"),
            );
        }
    }
}

#[test]
#[ignore = "compares view, window and screen edges with AppKit"]
fn window_content_and_screen_insets() {
    let source = r#"
type Rect = { x: number, y: number, width: number, height: number }
type Insets = { top: number, right: number, bottom: number, left: number }
type ChainEntry = { number: number?, relation: string?, kinds: string[], frame: Rect?, insets: Insets? }
type Chain = { available: bool, generation: number, entries: ChainEntry[]? }
fn raw(e: ChainEntry) -> number = match e.insets { case some(i) => i.top, case none => -1 }
fn entriesOf(c: Chain) -> ChainEntry[] = match c.entries { case some(list) => list, case none => [] }
fn relationTop(c: Chain, kind: string) -> number = match entriesOf(c).filter(e => match e.relation { case some(r) => r == kind, case none => false }).at(0) { case some(e) => raw(e), case none => -2 }
fn firstTop(c: Chain) -> number = match c.entries { case some(es) => match es.at(0) { case some(e) => raw(e), case none => -2 }, case none => -3 }
type ScrollReading = { adjustedContentInset: Insets }
type ScrollBox = { scroll: ScrollReading? }
fn describe(e: Insets) -> string = `${e.top},${e.right},${e.bottom},${e.left}`
type Box = { available: bool, generation: number, frame: Rect? }
fn heightOf(b: Box) -> number = match b.frame { case some(r) => r.height, case none => -1 }
component App
  resource port = exactGeometry("measured") as shape ScrollBox
  resource chain = exactNativeChain("sa-mac-content") as shape Chain
  resource content = exactGeometry("sa-mac-content") as shape Box
  resource screen = exactGeometry("sa-mac-screen") as shape Box
  state covered = false
  state margins = false
  action adjust
    margins = !margins
  state rows = range(80)
  state answer = ""
  action sample
    let box = frame("badge")
    answer = `${round(box.x)},${round(box.y)},${round(box.width)},${round(box.height)}`
  action toggle
    covered = !covered
  view
    main viewport-fit=(covered ? "cover" : "auto") width="100%" height="100%"
      column id="sa-mac-content" height="var(--exact-window-content-safe-area-inset-top, 1px)" testId="content"
      column id="sa-mac-screen" height="var(--exact-screen-safe-area-inset-top, 1px)" testId="screen"
      text `${round(heightOf(content))},${round(heightOf(screen))}` testId="readout"
      text `${round(relationTop(chain, "window-content"))},${round(relationTop(chain, "screen"))},${round(firstTop(chain))}` testId="native"
      column height="env(safe-area-inset-top)" testId="view"
      column width=100 height=80 scale=0.5 translate="10% 25%"
        column id="badge" width=40 height=20 translate="6px 4px" rotate="90deg" testId="badge"
      text answer testId="answer"
      button "Sample" press=sample testId="sample"
      button "Toggle" press=toggle testId="toggle"
      button "Adjust" press=adjust testId="adjust"
      text (match port.scroll { case some(s) => describe(s.adjustedContentInset), case none => "absent" }) testId="adjusted"
      list id="measured" virtualized=true listStyle="none" width=240 height=200 estimated-item-height=40 testId="port"
        -exact-scroll-content-inset=(margins ? "12px 4px 14px 6px" : "unset")
        -exact-scroll-indicator-adjustment=(margins ? "none" : "unset")
        -exact-scroll-vertical-indicator-insets=(margins ? "18px 90px 17px" : "unset")
        -exact-scroll-horizontal-indicator-insets=(margins ? "80px 11px 70px 8px" : "unset")
        for i in rows key=`r${i}`
          row height=40
            text `Message ${i}`
"#;
    for worker in [false, true] {
        exercise_list_fixture(worker, "Bands", source, include_str!("WindowInsets.swift"));
    }
}

#[test]
#[ignore = "checks region-only style reads in a split window"]
fn header_search_regions() {
    let source = include_str!("search.contract")
        .replace(
            "var(--exact-safe-area-inset-left)",
            "var(--exact-layout-margins-inset-left, 9px)",
        )
        .replace(
            "var(--exact-safe-area-inset-right)",
            "env(-exact-readable-content-corners-inset-right, 9px)",
        );
    assert!(!source.contains("--exact-safe-area-inset-"));
    for worker in [false, true] {
        exercise_list_fixture(
            worker,
            "Regions",
            &source,
            include_str!("SearchWindow.swift"),
        );
    }
}

#[test]
#[ignore = "grows a controlled editor on the worker"]
fn growing_on_appkit() {
    exercise_growth(true);
}

#[test]
#[ignore = "grows a controlled editor on a direct session"]
fn growing_on_main() {
    exercise_growth(false);
}

fn exercise_growth(worker: bool) {
    exercise_list_fixture(
        worker,
        "Growing",
        include_str!("growing.contract"),
        include_str!("GrowingWindow.swift"),
    );
}

fn exercise_fields(worker: bool) {
    exercise_list_fixture(
        worker,
        "Fields",
        include_str!("fields.contract"),
        include_str!("FieldsWindow.swift"),
    );
}

#[test]
#[ignore = "routes keys through the focused pane and live document order on the worker"]
fn list_keys_on_appkit() {
    exercise_keys(true);
}

#[test]
#[ignore = "routes keys through the focused pane and live document order on main"]
fn list_keys_on_main() {
    exercise_keys(false);
}

fn exercise_keys(worker: bool) {
    exercise_list_fixture(
        worker,
        "Keys",
        include_str!("keys.contract"),
        include_str!("KeysWindow.swift"),
    );
    // A key handler can remove the focused editor without requesting focus or blur.
    exercise_list_fixture(
        worker,
        "Dismiss",
        r#"component App:
  state rows = range(80)
  state open = true
  state query = ""
  state keys = ""
  state log = ""
  state palette = false
  action edit(k: string):
    keys = keys + k
    if k == "Escape":
      open = false
  action listKey(k: string):
    if k == "p":
      palette = true
    else:
      log = log + k
  action paletteKey(k: string):
    log = log + "P" + k
    palette = false
  view:
    column:
      if open:
        input(bind=query, keydown=edit, testId="field", aria-label="Find", width=180, height=30)
      if palette:
        row keydown=paletteKey:
          text "Choose"
      column keydown=listKey:
        text(log, testId="log")
        text(query, testId="query")
        text(keys, testId="keys")
        list virtualized=true width=320 height=180:
          for i in rows key=i:
            row height=40:
              text `Row ${i}`
"#,
        include_str!("DismissWindow.swift"),
    );
}

#[test]
#[ignore = "drag a narrow divider with a worker list open"]
fn list_pointer_on_appkit() {
    exercise_pointer(true);
}

#[test]
#[ignore = "drag a narrow divider with a direct list open"]
fn list_pointer_on_main() {
    exercise_pointer(false);
}

fn exercise_pointer(worker: bool) {
    exercise_list_fixture(
        worker,
        "Pointer",
        include_str!("pointer.contract"),
        include_str!("PointerWindow.swift"),
    );
}

#[test]
#[ignore = "checks the advances of an unstyled system family on an AppKit worker"]
fn system_label_widths_on_appkit() {
    exercise_weights(true);
}

#[test]
#[ignore = "checks changes of backing scale in a direct AppKit window"]
fn system_label_widths_on_main() {
    exercise_weights(false);
}

fn exercise_weights(worker: bool) {
    exercise_list_fixture(
        worker,
        "Weights",
        include_str!("weights.contract"),
        include_str!("WeightsWindow.swift"),
    );
}

#[test]
#[ignore = "checks pinned grouped headings in a worker window"]
fn section_headers_on_appkit() {
    exercise_headers(true);
}

#[test]
#[ignore = "checks pinned grouped headings with the worker disabled"]
fn section_headers_on_main() {
    exercise_headers(false);
}

fn exercise_headers(worker: bool) {
    exercise_list_fixture(
        worker,
        "Headers",
        include_str!("headers.contract"),
        include_str!("HeadersWindow.swift"),
    );
}

#[test]
#[ignore = "compares shaped text pixels on the AppKit worker and direct session"]
fn list_shaped_text_on_appkit() {
    let render = |worker| {
        let home = exercise_list_fixture(
            worker,
            "Shaped",
            r#"component App
  state rows = range(80)
  view
    list virtualized=true listStyle="none" width="100%" height=210 testId="rows"
      for i in rows key=`r${i}`
        row height=70 width="100%" gap=8
          text `Mail ${i}: 日本語 العربية` text-wrap="balance" font-size=17 width=190 testId=`mail-${i}`
          text (i < 40 ? "Inbox" : "शुभ दिन") text-wrap="balance" font-size=(i < 40 ? 14 : 21) font-weight=700 width=140 testId=`folder-${i}`
"#,
            include_str!("ShapedWindow.swift"),
        );
        let pixels = home.path().join("pixels");
        let released = fs::read(&pixels).unwrap();
        fs::rename(&pixels, home.path().join("hold")).unwrap();
        run_window(&home, "ListShaped", Some("--exact-background"));
        assert!(
            fs::read(&pixels).unwrap() == released,
            "held jump drew different rows"
        );
        released
    };
    let worker = render(true);
    let direct = render(false);
    assert!(
        !worker.is_empty() && worker == direct,
        "shaped list pixels differ"
    );
}

#[test]
#[ignore = "runs the offscreen AppKit scroll position fixture on the worker"]
fn authored_positions_on_worker() {
    authored_positions(true);
}

#[test]
#[ignore = "runs the offscreen AppKit scroll position fixture on the captured session"]
fn authored_positions_on_main() {
    authored_positions(false);
}

fn authored_positions(worker: bool) {
    exercise_list_fixture(
        worker,
        "Positions",
        include_str!("positions.contract"),
        include_str!("PositionsWindow.swift"),
    );
}

fn exercise_list_fixture(
    worker: bool,
    case: &str,
    contract: &str,
    fixture: &str,
) -> tempfile::TempDir {
    let name = format!("List{case}");
    let compact_toolbar = worker && matches!(case, "Search" | "Regions");
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    fs::write(dir.join("app.contract"), contract).unwrap();
    if case == "Spring" || case == "Share" {
        fs::create_dir(dir.join("assets")).unwrap();
        fs::write(
            dir.join("assets/sender.png"),
            include_bytes!("assets/sender.png"),
        )
        .unwrap();
    }
    if case == "Video" {
        fs::create_dir(dir.join("assets")).unwrap();
        fs::write(dir.join("assets/clip.mp4"), include_bytes!("clip.mp4")).unwrap();
    }
    fs::write(
        dir.join("app.json"),
        serde_json::json!({
            "data": if case == "Collection" { vec!["markdown-links"] } else { vec![] },
            "app":{"name":name,"id":format!("org.example.{}",name.to_lowercase())},
            "host":{"macos":{"workerEngine":worker,"window":{"keepRunning":case == "Windows", "compactToolbar":compact_toolbar}}}
        })
        .to_string(),
    )
    .unwrap();
    let suffix = if worker { "" } else { "-direct" };
    let out = format!("target/macos-{}{suffix}", case.to_lowercase());
    exercise_window(
        dir,
        &workspace_root().join(out),
        &name,
        &format!("private let expectsWorker = {worker}\n{fixture}"),
        false,
    )
}

fn exercise_mail(ibex: bool) {
    let ws = workspace_root();
    let out = std::env::var_os("EXACT_MAIL_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| ws.join("target/macos-mail"));
    let app = ws.join("host/macos/tests/mail");
    let out = if ibex { out.join("ibex") } else { out };
    let copy = out.join("worker-mail");
    let requested = std::env::var("EXACT_APPLE_WORKER").ok().map(|v| v == "1");
    let worker = requested.unwrap_or(true);
    let app = if requested.is_some() || ibex {
        fs::create_dir_all(&copy).unwrap();
        fs::copy(app.join("app.contract"), copy.join("app.contract")).unwrap();
        fs::create_dir_all(copy.join("assets")).unwrap();
        fs::copy(
            app.join("assets/sender.png"),
            copy.join("assets/sender.png"),
        )
        .unwrap();
        if ibex {
            fs::copy(app.join("ibex.ts"), copy.join("app.ts")).unwrap();
        } else {
            fs::copy(app.join("store.rs"), copy.join("store.rs")).unwrap();
        }
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(app.join("app.json")).unwrap()).unwrap();
        if let Some(enabled) = requested {
            manifest["host"]["macos"]["workerEngine"] = enabled.into();
        }
        manifest["host"]["macos"]["store"] = (!ibex).into();
        fs::write(copy.join("app.json"), manifest.to_string()).unwrap();
        copy
    } else {
        app
    };
    let mode = std::env::var("EXACT_MAIL_VISIBLE").unwrap_or_default();
    if matches!(
        mode.as_str(),
        "live" | "physical" | "stage" | "replay" | "acceleration"
    ) {
        return live_mail(&app, &out, &mode, worker);
    }
    let visible = mode == "1";
    let home = exercise_window(
        &app,
        &out,
        "MailBench",
        concat!(
            include_str!("MailMaterials.swift"),
            "\n",
            include_str!("MailWindow.swift")
        ),
        visible,
    );
    // Each step depends on the preceding local turn, including the app reply to Tab.
    let probe = run_with_probe_and_script(
        &out.join("MailBench.app/Contents/MacOS/MailBench"),
        &home.path().join("script.json"),
        Some("key:Tab:48;key:j:38;key:s:1;range:batch:50"),
    );
    assert_eq!(probe["script"]["missed"], serde_json::json!([]));
    assert_eq!(probe["script"]["steps"], 4);
    let texts = probe["texts"].as_array().unwrap();
    for text in ["Updates", "Thread 50001", "later unread 50"] {
        assert!(texts.iter().any(|value| value == text), "missing {text}");
    }
    let bytes = fs::read(home.path().join("report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    fs::write(
        out.join(if visible {
            "desktop.json"
        } else {
            "offscreen.json"
        }),
        &bytes,
    )
    .unwrap();
    eprintln!("{}", String::from_utf8_lossy(&bytes));
    assert_eq!(report["worker"], worker);
    let [rows, key, ready] = ["launch_rows_ms", "launch_first_key_ms", "launch_ready_ms"]
        .map(|stage| report[stage].as_f64().unwrap());
    assert!(
        0.0 < rows && rows <= key && key <= ready,
        "{rows} {key} {ready}"
    );
    assert_eq!(report["sweep_gaps"], 0);
    assert_eq!(report["covers_viewport"], true);
    assert_eq!(report["missed_moves"], 0);
    assert_eq!(report["key_loop_rebuilds"], 0);
    assert_eq!(report["tracking_areas"], 1);
    assert_eq!(report["tab_rows_ms"].as_array().unwrap().len(), 50);
    if !visible {
        assert_eq!(report["archive_first_ms"].as_array().unwrap().len(), 24);
    }
    let actions = &report["actions"];
    if worker {
        // Most one-row advances stay inside the already mounted band.
        let follow = report["follow_posted"].as_u64().unwrap();
        let quiet = report["follow_quiet"].as_u64().unwrap();
        assert!(follow < quiet, "{follow} follow reports, {quiet} quiet");
        let scroll = report["scroll_posted"].as_u64().unwrap();
        assert!((1..120).contains(&scroll), "{scroll} reports for 240 steps");
    }
    assert_eq!(actions["f13"]["work"]["published"], 0);
    for (action, count) in [
        ("repeat_j_30ms", 40),
        ("repeat_j_60hz", 120),
        ("tab_rows", 50),
        ("escape", 96),
    ] {
        assert_eq!(actions[action]["n"], count, "{action}");
        assert_eq!(actions[action]["work"]["published"], count, "{action}");
        assert_eq!(actions[action]["work"]["created"], 0, "{action}");
    }
}

#[test]
fn mail_replay_attaches_to_the_shipping_entry() {
    let source = include_str!("../../swift/App.swift");
    let fixture = live_entry(source.to_owned());
    assert_eq!(fixture.matches("var mailLive: MailLive?").count(), 1);
    assert_eq!(fixture.matches("mailLive!.start()").count(), 1);
    for required in [
        "view.bootIfNeeded()",
        "win.makeKeyAndOrderFront(nil)",
        "app.run()",
    ] {
        assert_eq!(fixture.matches(required).count(), 1, "{required}");
    }
}

// An empty AppKit scroll queue does not tell us whether the engine has
// finished publishing the last scroll. Use the existing worker barrier.
pub(super) fn live_bridge(root: &Path, worker: bool) -> PathBuf {
    let bridge = root.join("MailBridge.h");
    let query = if worker {
        r#"bool exact_worker_settled(void *, bool);
static inline bool mailSessionSettled(void *session) {
  return exact_worker_settled(session, true);
}"#
    } else {
        "static inline bool mailSessionSettled(void *session) { return true; }"
    };
    fs::write(&bridge, format!("#include \"Bridge.h\"\n{query}\n")).unwrap();
    bridge
}

// Keep the selected window's responder overrides in both exercises.
pub(super) fn window_input(root: &Path, superclass: &str) -> PathBuf {
    let input = root.join("Input.swift");
    let source = include_str!("../../swift/Input.swift");
    let base = "class ExactWindow: NSWindow";
    assert_eq!(source.matches(base).count(), 1);
    fs::write(
        &input,
        source.replace(base, &format!("class ExactWindow: {superclass}")),
    )
    .unwrap();
    input
}

// The opt-in replay and trackpad tests use a foreground NSWindow.
pub(super) fn live_entry(source: String) -> String {
    let policy = "app.setActivationPolicy(";
    let activate = "win.makeKeyAndOrderFront(nil)\n      NSApp.activate(ignoringOtherApps: true)";
    let boot = "    view.bootIfNeeded()";
    for anchor in [policy, activate, boot, "  private var window: ExactWindow?"] {
        assert_eq!(source.matches(anchor).count(), 1, "{anchor}");
    }
    source
        .replace(
            "  private var window: ExactWindow?",
            "  var mailLive: MailLive?\n  private var window: ExactWindow?",
        )
        .replace(
            policy,
            "app.setActivationPolicy(!MailLive.foreground ? .accessory : ",
        )
        .replace(
            boot,
            &format!("{boot}\n    defer {{\n      mailLive = MailLive(win, view)\n      mailLive!.start()\n    }}"),
        )
        .replace(
            activate,
            &format!("if MailLive.foreground {{\n        {activate}\n      }} else {{ win.orderFront(nil) }}"),
        )
}

fn live_mail(app: &Path, out: &Path, mode: &str, worker: bool) {
    let home = build_window_fixture(
        app,
        out,
        "MailBench",
        include_str!("MailLive.swift"),
        WindowMode::Live,
    );
    let bundle = home.path().join("MailBench.app");
    assert!(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&bundle)
        .status()
        .unwrap()
        .success());
    if mode == "stage" {
        eprintln!("Staged MailBench.app in {}", home.keep().display());
        return;
    }
    let physical = mode == "physical";
    let arg = match mode {
        "physical" => Some("--trackpad"),
        "replay" => Some("--replay"),
        "acceleration" => Some("--exact-background"),
        _ => None,
    };
    run_window(&home, "MailBench", arg);
    let bytes = fs::read(home.path().join("report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    fs::write(out.join("live.json"), &bytes).unwrap();
    eprintln!("{}", String::from_utf8_lossy(&bytes));
    assert_eq!(report["worker"], worker);
    assert_eq!(report["repeat"]["dispatch"]["n"], 64);
    assert_eq!(report["repeat"]["to_next_target"]["n"], 64);
    assert_eq!(report["hidden"], mode == "acceleration");
    if matches!(mode, "replay" | "acceleration") {
        let count = if mode == "replay" { 400 } else { 254 };
        assert_eq!(report["sweep"]["dispatch"]["n"], count);
        assert_eq!(report["sweep"]["to_next_target"]["n"], count);
        assert_eq!(
            report["frame_intervals"]["n"],
            report["callback_intervals"]["n"]
        );
        assert!(report["callback_intervals"]["n"].as_u64().unwrap() >= count);
        assert!(report["offset"].as_f64().unwrap().abs() <= 1.0);
        assert_eq!(report["idle_scroll_posts"], 0);
        assert!(report["peak_offset"].as_f64().unwrap() > 6_000.);
        assert_eq!(report["occluded_frames"], 0);
        assert_eq!(report["settled"], true);
    }
    if physical {
        assert!(report["drag"]["dispatch"]["n"].as_u64().unwrap() > 0);
        assert!(report["clip"]["to_commit"]["n"].as_u64().unwrap() > 0);
        assert_eq!(
            report["clip"]["to_commit"]["n"],
            report["clip"]["to_next_target"]["n"]
        );
        assert_eq!(report["valid_scroll"], true);
        assert_eq!(report["settled"], true);
    }
    assert_eq!(report["missed_moves"], 0);
    assert_eq!(report["uncovered_frames"], 0);
}

#[test]
fn multiple_email_links_only_the_address_editor() {
    let config = exact_macos::MacosAppConfig::defaults_for("Addresses");
    for (attrs, tokens) in [
        (r#"type="email" multiple"#, true),
        (r#"type="EMAIL" multiple=true"#, true),
        (r#"type="email""#, false),
        (r#"type="email" multiple=false"#, false),
        (r#"type="text""#, false),
    ] {
        let src = format!("component App:\n  state to = \"\"\n  view:\n    input {attrs} bind=to aria-label=\"To\"\n");
        let plan = contract::compile(&src).unwrap();
        let selected = exact_macos::select::select_for_plan(&plan, &config, true);
        let (_, links) = exact_macos::links::emit_links(&selected);
        assert_eq!(links.contains("SceneRecipientField"), tokens, "{attrs}");
    }
    let file = contract::compile(
        "component App:\n  view:\n    input type=\"file\" multiple aria-label=\"Attachments\"\n",
    )
    .unwrap();
    let selected = exact_macos::select::select_for_plan(&file, &config, true);
    assert!(!selected.recipient_fields);
    for attrs in [
        r#"type="text" multiple"#,
        r#"type="password" multiple=true"#,
        r#"type="email" accept="image/*""#,
        r#"type="email" capture="user""#,
    ] {
        let src = format!("component App:\n  view:\n    input {attrs} aria-label=\"To\"\n");
        assert!(contract::compile(&src).is_err(), "{attrs}");
    }
}

#[test]
#[ignore = "exercises AppKit spring navigation and a text drop in a worker window"]
fn spring_loaded_drop_on_appkit() {
    exercise_spring_drop(true);
}

#[test]
#[ignore = "exercises AppKit spring navigation and a text drop on the main thread"]
fn spring_loaded_drop_on_main() {
    exercise_spring_drop(false);
}

fn exercise_spring_drop(worker: bool) {
    exercise_list_fixture(
        worker,
        "Spring",
        include_str!("spring.contract"),
        include_str!("SpringWindow.swift"),
    );
}

#[test]
#[ignore = "exercises the native clip view in a covering window"]
fn collection_sides_on_appkit() {
    exercise_collection_sides(true);
}

#[test]
#[ignore = "exercises the native clip view on the main thread"]
fn collection_sides_on_main() {
    exercise_collection_sides(false);
}

fn exercise_collection_sides(worker: bool) {
    exercise_list_fixture(
        worker,
        "Collection",
        r#"
keyframes appear:
  from opacity=0
keyframes vanish:
  to opacity=0 translate="0% 50%"
keyframes spin:
  from rotate="0deg"
  to rotate="360deg"
keyframes rise:
  from opacity=0 translate="10px 8px"

routes nav:
  home "/" split width=280 minWidth=800:
    detail "/detail"
  index "/index"
component App:
  state rows = range(80)
  action open:
    nav = push(nav, "/detail")
  view:
    main navigationBack="back" navigationKey=`${top(nav).id}` viewport-fit="cover" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "index":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            list virtualized=true listStyle="none" width=280 height=240 estimated-item-height=48:
              for i in rows key=i:
                row height=48:
                  text `Collection ${i}`
        if e.name == "detail":
          column navigationKey=`${e.id}` position="absolute" inset=0 scale=0.5 testId="detail" background-color="purple":
            text "Detail"
        if e.name == "home":
          column navigationKey=`${e.id}` navigationScroll="photos" position="absolute" inset=0 navigationBar="auto":
            header:
              h1 "Collection"
            scroll id="photos" testId="port" flex=1 min-height=0:
              column padding-left=26 padding-right=26:
                Cards(min=160)
                button "Open" press=open testId="open"
                view height=1200

component Cards:
  props:
    min: number
  state step = 0
  state still = false
  state wide = false
  state swapped = false
  state visible = false
  action fade:
    visible = !visible
  action reorder:
    swapped = !swapped
  action resize:
    wide = true
  action toggle:
    step = (step + 1) % 4
  action reverse:
    step = 0
  action stop:
    still = true
    wide = false
  view:
    view display="grid" grid-template-columns=`repeat(auto-fill, minmax(${min}px, 1fr))` gap=14 justify-items="center":
      view position="relative" width="100%" max-width=320 aspect-ratio=1 background-color="blue" testId="first":
        view position="absolute" inset=0 scale=(step == 0 ? 0.5 : step == 1 ? 1 : step == 2 ? -0.5 : 0) transform-origin="0 0" transition=(still ? "none" : "scale 350ms ease") testId="cover" background-color="green":
          button "Cover" width="100%" height="100%" press=toggle testId="tile" background-color="red"
      button "Toggle" press=toggle width="100%" max-width=320 aspect-ratio=1 background-color="red" testId="second"
      button "Reverse" press=reverse width="100%" max-width=320 aspect-ratio=1 background-color="green" testId="third"
      view width=(wide ? 240 : 120) height=100 background-color="blue" testId="pivot" box-shadow="0 2px 6px rgba(0, 0, 0, 0.12), 0 1px 3px black" scale=(step == 1 ? 1 : 0.5) opacity=(step == 1 ? 1 : 0.25) transform-origin="100% 100%" transition=(still ? "none" : "scale 350ms ease, opacity 350ms ease")
      view width=80 height=40 background-color="red" testId="slide" scale=(step == 1 ? 1 : 0.5) translate=(step == 1 ? "60px 0px" : "0px 0px") transition=(still ? "none" : "scale 350ms ease, translate 700ms linear")
      view width=60 height=40 testId="color" background-color=(step == 1 ? "blue" : "red") transition=(still ? "none" : "background-color 350ms linear")
      view width=64 height=80 testId="shade" background-color="white" background-image=(step == 1 ? "none" : "linear-gradient(to top, rgba(0,0,0,0.8) 0%, transparent 50%)")
      text (step == 1 ? "Two lakes" : "One [mountain](https://example.org/peak)") markup="markdown" data-markdown-links="true" width=140 height=48 user-select="text" white-space="pre-line" line-height=1.294 testId="reader"
      text "A long line followed by several more words" width=80 height=64 user-select="text" line-clamp=1 text-overflow="ellipsis" pointer-events="none" testId="clamped-reader"
      button "Stop" press=stop testId="stop"
      button "Resize" press=resize testId="resize"
      button "Reorder" press=reorder testId="reorder"
      view width="100%" height=60 background-color="gray" testId="fluid" -exact-layout-transition="300ms ease"
      view width=160 height=70 background-color="gray" testId="tray":
        column width=60 height=25 margin-left=(wide ? 40 : 0):
          view width=50 height=25 background-color="blue" testId="nested" -exact-layout-transition="300ms ease"
        view width=(wide ? 100 : 50) height=25 background-color="blue" testId="percent"
          translate=(wide ? "50% 0px" : "0% 0px") transition="translate 300ms linear"
          -exact-layout-transition="300ms linear"
        view width=(wide ? 100 : 50) height=15 background-color="red" testId="immediate"
          translate=(wide ? "50% 0px" : "0% 0px") transition="translate 300ms linear"
          -exact-layout-transition=(wide ? "none" : "300ms linear")
        if visible:
          view position="absolute" left=5 top=3 width=90 height=40 background-color="green" opacity=0.8 testId="badge":
            animation=(still ? "none" : "appear 200ms ease both")
            -exact-exit-animation=(still ? "none" : "vanish 350ms ease both, spin 350ms linear, spin 350ms ease")
            view position="absolute" top=0 right=0 width=30 height=14 background-color="red" testId="stripe"
            button "Remove" press=fade testId="removeBadge" width=40 height=35
      view width=76 height=76 backgroundMaterial=(visible ? "glass" : "none") border-radius=24 testId="medal"
      button "Fade" testId="fade" press=fade
      view width=20 height=20 background-color="red" testId="spinner"
        animation=(visible ? "spin 800ms linear infinite" : "spin 800ms linear infinite, spin 400ms linear infinite")
      view width=80 height=30 background-color="blue" testId="toast" translate="10px 0px" animation="rise 200ms ease-out both"
      row width=160 height=55:
        for name in (swapped ? ["lake", "park"] : ["park", "lake"]) key=name:
          view testId=name width=(wide ? 75 : 60) height=(wide ? 50 : 40) background-color="blue"
            scale=(name == "lake" && swapped ? 0.5 : 1) transition="scale 350ms ease"
            -exact-layout-transition=(still ? "none" : "-exact-spring(438.6, 41.9, 1)")
"#,
        include_str!("CollectionWindow.swift"),
    );
}

#[test]
#[ignore = "records URL delivery after worker acknowledgement"]
fn open_url_on_appkit() {
    exercise_open_url(true);
}

#[test]
#[ignore = "records URL delivery on a direct session"]
fn open_url_on_main() {
    exercise_open_url(false);
}

fn exercise_open_url(worker: bool) {
    exercise_list_fixture(
        worker,
        "OpenURL",
        include_str!("open_url.contract"),
        include_str!("OpenURLWindow.swift"),
    );
}

#[test]
#[ignore = "checks native sharing after a worker scene acknowledgement"]
fn list_share_on_appkit() {
    exercise_list_share(true);
}

#[test]
#[ignore = "checks native sharing on a direct AppKit session"]
fn list_share_on_main() {
    exercise_list_share(false);
}

fn exercise_list_share(worker: bool) {
    exercise_list_fixture(
        worker,
        "Share",
        include_str!("share.contract"),
        include_str!("ShareWindow.swift"),
    );
}

#[test]
#[ignore = "holds the first local store answer across native window keystrokes"]
fn opening_keys_wait_for_local_rows() {
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    fs::write(
        dir.join("app.json"),
        r#"{
        "app":{"name":"Opening","id":"org.example.opening"},
        "host":{"macos":{"store":true,"workerEngine":true}}
    }"#,
    )
    .unwrap();
    fs::write(
        dir.join("app.contract"),
        r#"component App:
  state log = ""
  resource row = firstRow() as shape string else empty()
  action record(k: string):
    log = log + row + k
  view:
    column keydown=record:
      text row testId="row"
      text log testId="log"
      list virtualized=true width=320 height=180:
        for i in range(80) key=`r${i}`:
          row height=40:
            text `${row} ${i}`
"#,
    )
    .unwrap();
    fs::write(
        dir.join("store.rs"),
        r#"pub struct Store;
impl Store {
    pub fn open(_: std::path::PathBuf) -> Result<Self, String> { Ok(Self) }
    pub fn call(&mut self, _: &str, _: &[u8]) -> exact_engine_api::Reply {
        let start = std::time::Instant::now();
        while !std::path::Path::new("release-row").is_file() {
            assert!(start.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let row = exact_plan::Value::str("row");
        exact_engine_api::Reply::Called(Ok(row.to_bytes()))
    }
}"#,
    )
    .unwrap();
    exercise_window(
        dir,
        &workspace_root().join("target/macos-opening"),
        "Opening",
        include_str!("OpeningWindow.swift"),
        false,
    );
}

#[test]
#[ignore = "builds and starts two signed AppKit windows"]
fn mac_store_relinks_its_cargo_library() {
    let app = tempfile::Builder::new()
        .prefix("store app ")
        .tempdir()
        .unwrap();
    let dir = app.path();
    let out = workspace_root().join("target/macos-store-package");
    fs::write(
        dir.join("app.json"),
        r#"{
        "app":{"name":"StoreMail","id":"org.example.storemail"},
        "host":{"macos":{"store":true,"workerEngine":true}},
        "rust":{"module":{"package":"mail-data"}}
    }"#,
    )
    .unwrap();
    fs::write(
        dir.join("app.contract"),
        r#"component App:
  resource title = subject() as shape string
  view:
    text title testId="subject"
"#,
    )
    .unwrap();
    fs::write(
        dir.join("store.rs"),
        r#"
pub struct Store;
impl Store {
    pub fn open(_: std::path::PathBuf) -> Result<Self, String> { Ok(Self) }
    pub fn call(&mut self, name: &str, _: &[u8]) -> exact_engine_api::Reply {
        assert_eq!(name, "subject");
        let reply = exact_plan::Value::str(mail_data::subject());
        exact_engine_api::Reply::Called(Ok(reply.to_bytes()))
    }
}"#,
    )
    .unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        r#"[package]
name='mail-data'
version='1.0.0'
edition='2021'
[workspace]
[dependencies]
expose={path='expose'}
"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("expose/src")).unwrap();
    fs::write(
        dir.join("expose/Cargo.toml"),
        "[package]\nname='expose'\nversion='1.0.0'\nedition='2021'\n[lib]\nproc-macro=true\n",
    )
    .unwrap();
    fs::write(
        dir.join("expose/src/lib.rs"),
        r#"use proc_macro::TokenStream;
#[proc_macro_attribute]
pub fn entry(_: TokenStream, item: TokenStream) -> TokenStream {
    item
}
"#,
    )
    .unwrap();
    fs::create_dir(dir.join("src")).unwrap();
    let source = dir.join("src/lib.rs");
    for subject in ["First", "Revised"] {
        fs::write(
            &source,
            format!("#[expose::entry]\npub fn subject() -> &'static str {{ {subject:?} }}"),
        )
        .unwrap();
        if !dir.join("Cargo.lock").exists() {
            assert!(Command::new("cargo")
                .current_dir(dir)
                .args(["generate-lockfile", "--offline"])
                .status()
                .unwrap()
                .success());
        }
        let exercise = r#"
extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let host = sessionView else { fatalError("missing session") }
    let timeout = Date().addingTimeInterval(5)
    while Date() < timeout {
      if let node = host.testIds.first(where: { $0.value == "subject" })?.key,
        let text = host.snapshot?.text(node), !text.isEmpty {
        guard text == "EXPECTED" else { fatalError("stale subject \(text)") }
        return
      }
      RunLoop.main.run(until: Date().addingTimeInterval(0.01))
    }
    fatalError("missing subject")
  }
}
"#
        .replace("EXPECTED", subject);
        exercise_window(dir, &out, "StoreMail", &exercise, false);
    }
}
