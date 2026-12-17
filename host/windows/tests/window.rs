use exact_windows::{Display, Frame, Held, Input::*};

fn boot() -> Display {
    let plan = contract::compile(include_str!("tally.contract")).unwrap();
    Display::boot(
        exact_plan::Plan::decode(&plan.encode()).unwrap(),
        (320, 240),
        96,
    )
    .unwrap()
}

#[test]
fn pointer_and_keyboard_reach_the_visible_controls() {
    let mut display = boot();
    let mut frames = Vec::new();
    let mut show = |frame: Frame, _| {
        frames.push(frame.clone());
        Ok(frame)
    };
    display.dispatch(Expose, &mut show).unwrap();
    let button = display.host.presented().unwrap().controls[0].rect;
    let (x, y) = (button.x + 8, button.y + 8);
    let targets = display.targets();
    let pressed = targets.capture(Down(x, y));
    let released = targets.capture(Up(x, y));
    display.deliver(pressed, &mut show).unwrap();
    display.deliver(released, &mut show).unwrap();
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
    let added = display.host.presented().unwrap().frame.clone();
    display
        .dispatch(Stroke("Enter", Held::default(), true), &mut show)
        .unwrap();
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
    display
        .dispatch(Stroke("Tab", Held::default(), false), &mut show)
        .unwrap();
    display
        .dispatch(Stroke("Enter", Held::default(), false), &mut show)
        .unwrap();
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
    display.dispatch(Resize((640, 300), 96), &mut show).unwrap();
    assert_eq!(frames.last().unwrap().width, 640);
    assert_ne!(frames[0], added);
}

#[test]
fn seeded_lost_capture_and_failed_present() {
    let mut display = boot();
    display.dispatch(Expose, |f, _| Ok(f)).unwrap();
    let button = display.host.presented().unwrap().controls[0].rect;
    let (x, y) = (button.x + 8, button.y + 8);
    for input in [Down(x, y), Cancel, Up(x, y)] {
        display.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
    display
        .dispatch(Resize((320, 240), 96), |_, _| panic!("idle repaint"))
        .unwrap();
    let refused = display.dispatch(Resize((640, 300), 96), |_, _| Err("lost surface".into()));
    assert_eq!(refused.unwrap_err(), "lost surface");
    assert_eq!(display.host.presented().unwrap().frame.width, 320);
    assert!(display.host.stale());
}

#[test]
fn seeded_queued_click_never_activates_the_replacement_at_the_same_pixel() {
    let plan = contract::compile(
        r#"component App
  state picked = 0
  action setRow(n: number)
    picked = n
  view
    column
      text `Selected: ${picked}` testId="picked"
      scroll height=80
        for n in [1, 2, 3, 4, 5, 6] key=n
          button `Item ${n}` height=40 press=setRow(n)
"#,
    )
    .unwrap();
    let mut display = Display::boot(plan, (640, 480), 192).unwrap();
    display.dispatch(Expose, |f, _| Ok(f)).unwrap();
    let first = display.host.presented().unwrap().controls[0].rect;
    let (x, y) = (2 * (first.x + 10), 2 * (first.y + 10));
    let targets = display.targets();
    let queued = [targets.capture(Down(x, y)), targets.capture(Up(x, y))];
    display.dispatch(Wheel(x, y, 40.0), |f, _| Ok(f)).unwrap();
    for event in queued {
        display.deliver(event, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("picked").as_deref(), Some("Selected: 0"));
    for event in [Down(x, y), Up(x, y)] {
        display.dispatch(event, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("picked").as_deref(), Some("Selected: 2"));
    let expected = display.host.presented().unwrap().frame.clone();
    let mut replay = None;
    display
        .dispatch(Expose, |frame, _| {
            replay = Some(frame.clone());
            Ok(frame)
        })
        .unwrap();
    assert_eq!(replay.as_ref(), Some(&expected));
    assert!(!display
        .dispatch(Close, |_, _| panic!("paint on exit"))
        .unwrap());
}

#[test]
fn seeded_inactive_editor_is_refused_at_boot() {
    let plan = contract::compile(
        r#"routes nav:
  home "/":
    edit "/edit"
component App:
  state name = ""
  action rename(v: string):
    name = v
  action open:
    nav = push(nav, "/edit")
  view:
    column:
      button "Edit" press=open
      if top(nav).name == "edit":
        input value=name input=rename aria-label="Name"
"#,
    )
    .unwrap();
    refused(plan, "text services");
}

fn refused(plan: exact_plan::Plan, reason: &str) {
    match Display::boot(plan, (320, 240), 96) {
        Err(error) => assert!(error.contains(reason), "expected {reason} in {error}"),
        Ok(_) => panic!("admitted a plan without {reason}"),
    }
}

#[test]
fn seeded_unlinked_sources_and_images_are_refused_at_boot() {
    let source = r#"type Word = { word: string }
component App:
  resource label = lookup() as shape Word else empty()
  view:
    text label.word
"#;
    refused(contract::compile(source).unwrap(), "lookup");
    refused(
        contract::compile(include_str!(
            "../../../apps/web-fixture/requests/scalar.contract"
        ))
        .unwrap(),
        "HTTP",
    );
    refused(
        contract::compile(
            "component App:\n  view:\n    image \"cover.png\" aria-label=\"Cover\"\n",
        )
        .unwrap(),
        "Image",
    );
}

#[test]
fn seeded_monitor_change_preserves_the_tally_and_targets_the_displayed_button() {
    let mut display = boot();
    display.dispatch(Expose, |f, _| Ok(f)).unwrap();
    let original = display.host.presented().unwrap().frame.clone();
    let button = display.host.presented().unwrap().controls[0].rect;
    for (dpi, pixels) in [(120, (400, 300)), (144, (480, 360)), (192, (640, 480))] {
        let mut shown = Vec::new();
        display
            .dispatch(Resize(pixels, dpi), |frame, dest| {
                assert!(frame == original, "layout changed at {dpi} DPI");
                shown.push(dest);
                Ok(frame)
            })
            .unwrap();
        assert_eq!(shown, [pixels]);
        display
            .dispatch(Resize(pixels, dpi), |_, _| panic!("unchanged client"))
            .unwrap();
    }
    // The unscaled coordinates are above the button at double density.
    let (x, y) = (button.x + 8, button.y + 8);
    for input in [Down(x, y), Up(x, y), Down(x * 2, y * 2), Up(-1, y * 2)] {
        display.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
    for input in [Down(x * 2, y * 2), Up(x * 2, y * 2)] {
        display.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    display
        .dispatch(Resize((0, 0), 96), |_, _| panic!("empty client"))
        .unwrap();
    display
        .dispatch(Resize((640, 480), 96), |f, _| Ok(f))
        .unwrap();
    assert_eq!(display.host.size(), (640, 480));
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
}

#[test]
fn fractional_scale_covers_the_last_pixel_and_refuses_an_unknown_dpi() {
    let plan = contract::compile(include_str!("tally.contract")).unwrap();
    let mut display = Display::boot(plan, (401, 299), 120).unwrap();
    assert_eq!(display.host.size(), (321, 239));
    display
        .dispatch(Expose, |f, dest| {
            assert_eq!(dest, (401, 299));
            Ok(f)
        })
        .unwrap();
    assert!(display
        .dispatch(Resize((400, 300), 0), |_, _| panic!("invalid DPI"))
        .is_err());
    assert_eq!(display.host.size(), (321, 239));
}

#[test]
fn seeded_failed_scale_only_present_can_be_retried() {
    let mut display = boot();
    display.dispatch(Expose, |frame, _| Ok(frame)).unwrap();
    let scaled = || Resize((480, 360), 144);
    let lost = display.dispatch(scaled(), |_, _| Err("lost frame".into()));
    assert_eq!(lost.unwrap_err(), "lost frame");
    let mut retried = false;
    display
        .dispatch(scaled(), |frame, dest| {
            assert_eq!(dest, (480, 360));
            retried = true;
            Ok(frame)
        })
        .unwrap();
    assert!(retried);
}

#[cfg(windows)]
mod desktop;

#[test]
fn seeded_route_opens_at_its_url_and_uses_the_app_router() {
    let plan = contract::compile(include_str!(
        "../../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let program = exact_windows::Program::decode(&plan.encode(), "/items/a").unwrap();
    let mut display = Display::open(&program, (640, 480), 96, || {}).unwrap();
    display.dispatch(Expose, |f, _| Ok(f)).unwrap();
    assert_eq!(display.host.text("heading").as_deref(), Some("Item"));
    assert_eq!(display.host.url(), "/items/a");
    let id = display.host.find("about-link").unwrap();
    let controls = &display.host.presented().unwrap().controls;
    let about = controls
        .iter()
        .find(|c| c.node == id)
        .unwrap_or_else(|| panic!("missing {id} in {controls:?}"))
        .rect;
    let (x, y) = (about.x + 2, about.y + 2);
    for input in [Down(x, y), Up(x, y)] {
        display.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("heading").as_deref(), Some("About"));
    display
        .dispatch(Stroke("BrowserBack", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(display.host.text("heading").as_deref(), Some("Item"));
    assert_eq!(display.host.url(), "/items/a");
}

#[test]
fn seeded_input_from_another_window_cannot_change_the_tally() {
    let mut first = boot();
    let mut other = boot();
    first.dispatch(Expose, |f, _| Ok(f)).unwrap();
    other.dispatch(Expose, |f, _| Ok(f)).unwrap();
    let at = first.host.presented().unwrap().controls[0].rect;
    let (x, y) = (at.x + 4, at.y + 4);
    let targets = first.targets();
    for input in [Down(x, y), Up(x, y)] {
        other.deliver(targets.capture(input), |f, _| Ok(f)).unwrap();
    }
    assert_eq!(other.host.text("total").as_deref(), Some("Total: 0"));
}

#[test]
fn seeded_two_sessions_share_the_app_and_keep_navigation_local() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let plan = contract::compile(include_str!(
        "../../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let program = exact_windows::Program::decode(&plan.encode(), "/").unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let observed = wakes.clone();
    let mut a = Display::open(&program, (640, 480), 96, || {}).unwrap();
    let mut b = Display::open(&program, (480, 300), 96, move || {
        observed.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    for window in [&mut a, &mut b] {
        window.dispatch(Expose, |f, _| Ok(f)).unwrap();
    }
    let app = program.app();
    assert_eq!(app.window_count(), 2);
    let first = a.host.snapshot().header.session;
    assert_ne!(first, b.host.snapshot().header.session);
    a.host.press(a.host.find("about-link").unwrap()).unwrap();
    a.dispatch(Tick, |f, _| Ok(f)).unwrap();
    assert_eq!(a.host.url(), "/about");
    assert_eq!(b.host.url(), "/");
    assert_eq!(wakes.load(Ordering::Relaxed), 0);
    app.set_app_scheme(first, 2);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    drop(b);
    assert_eq!(app.window_count(), 1);
    app.set_app_scheme(first, 1);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    a.dispatch(Stroke("BrowserBack", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(a.host.url(), "/");
    drop(a);
    assert_eq!(app.window_count(), 0);
}

#[test]
fn reading_list_bookmark_follows_the_article_until_the_session_ends() {
    let bytes = contract::compile(include_str!("reading-list.contract"))
        .unwrap()
        .encode();
    let start = || {
        let program = exact_windows::Program::decode(&bytes, "/read/navigation").unwrap();
        let mut display = Display::open(&program, (640, 480), 96, || {}).unwrap();
        display.dispatch(Expose, |f, _| Ok(f)).unwrap();
        display
    };
    fn click(display: &mut Display, name: &str) {
        let node = display
            .host
            .find(name)
            .unwrap_or_else(|| panic!("no {name}"));
        let control = display
            .host
            .presented()
            .unwrap()
            .controls
            .iter()
            .find(|c| c.node == node)
            .unwrap();
        let rect = control.rect;
        let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
        assert!((0..640).contains(&x) && (0..480).contains(&y));
        for event in [Down(x, y), Up(x, y)] {
            display.dispatch(event, |f, _| Ok(f)).unwrap();
        }
    }
    let mut display = start();
    assert_eq!(
        display.host.text("heading").as_deref(),
        Some("Navigate by keyboard")
    );
    click(&mut display, "bookmark");
    click(&mut display, "home");
    assert_eq!(display.host.url(), "/");
    click(&mut display, "scale");
    assert_eq!(
        display.host.text("status").as_deref(),
        Some("No bookmark on this page")
    );
    click(&mut display, "home");
    click(&mut display, "navigation");
    assert_eq!(
        display.host.text("status").as_deref(),
        Some("Saved for this session")
    );
    drop(display);
    assert_eq!(
        start().host.text("status").as_deref(),
        Some("No bookmark on this page")
    );
}

#[test]
fn seeded_dirty_spare_and_failed_resize_preserve_the_displayed_frame() {
    use exact_windows::dispatch_reusing;
    let mut host = boot().host;
    let mut spare = vec![0x1234_5678; 320 * 240];
    let initial = spare.as_ptr();
    dispatch_reusing(&mut host, Expose, &mut spare, Ok).unwrap();
    let first = host.presented().unwrap();
    assert_eq!(first.frame.pixels.as_ptr(), initial);
    assert_eq!(first.frame, host.stage().frame);
    assert!(spare.is_empty());

    dispatch_reusing(&mut host, Size(384, 258), &mut spare, Ok).unwrap();
    assert_eq!(spare.as_ptr(), initial);
    spare.fill(0x1234_5678);
    dispatch_reusing(&mut host, Size(279, 233), &mut spare, Ok).unwrap();
    let shown = host.presented().unwrap().clone();
    assert_eq!(host.presented().unwrap().frame.pixels.as_ptr(), initial);
    assert_eq!(shown.frame, host.stage().frame);
    assert_eq!(shown.controls, host.stage().controls);
    let failed = dispatch_reusing(&mut host, Size(501, 320), &mut spare, |_| {
        Err("lost surface".into())
    });
    assert_eq!(failed.unwrap_err(), "lost surface");
    assert!(host.stale());
    assert_eq!(host.presented().unwrap().frame, shown.frame);
    assert_eq!(host.presented().unwrap().controls, shown.controls);
    dispatch_reusing(&mut host, Tick, &mut spare, Ok).unwrap();
    assert_eq!(host.presented().unwrap().frame, host.stage().frame);
}

#[test]
fn seeded_large_spare_is_released_when_the_window_shrinks() {
    use exact_windows::dispatch_reusing;
    let mut host = boot().host;
    let mut spare = Vec::new();
    dispatch_reusing(&mut host, Size(2048, 1025), &mut spare, Ok).unwrap();
    dispatch_reusing(&mut host, Size(320, 240), &mut spare, Ok).unwrap();
    assert_eq!(spare.capacity(), 0);
}
