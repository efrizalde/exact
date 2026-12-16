//! Regression tests for `host/linux` fixes:
//! - Unshown `open_modals` atomicity across pending revisions and modal `keydown` isolation
//! - Pointer leave clearing `pressed` state
//! - Unmounted field `typed` and `scroll` pruning + nested `reveal` offset calculation
//! - `Frame::fitted` pill border-radius overflow, vertical border-only dividers, and `Frame::picture` bounds

mod support;

use exact_linux::frame::{Clip, Frame, Picture, Rect, SQUARE};
use exact_linux::{Held, Key, Keys};
use support::text;

#[test]
fn unshown_open_modals_do_not_leak_before_presentation_and_modal_blocks_page_keydown() {
    let src = r#"component App
  state count = 0
  state pageKeyCount = 0
  action step
    count = count + 1
  action openDlg
    showModal("sure")
  action onPageKey(k: string)
    if k == "p"
      pageKeyCount = pageKeyCount + 1
      preventDefault()
  view
    column keydown=onPageKey width="100%" height="100%"
      text `${count}:${pageKeyCount}` testId="out"
      button press=step aria-keyshortcuts="x" appearance="none" testId="step"
        text "Step"
      button press=openDlg aria-keyshortcuts="m" appearance="none" testId="open"
        text "Open"
      dialog id="sure" width=120 height=60
        button press=step appearance="none" testId="yes"
          text "Yes"
"#;
    let mut host = support::boot(src, (240, 160));

    // Trigger Revision 1 (`unshown = Some(1)`), then open modal in Revision 2 before presenting Rev 1.
    host.key(Key::Named("x")).unwrap();
    assert_eq!(text(&host, "out"), "1:0");
    host.key(Key::Named("m")).unwrap();
    assert!(
        host.companion().open_modals.is_empty(),
        "Revision 2's open_modals must not leak into unshown Revision 1"
    );
    // Escape while Revision 2 is still unshown must NOT dismiss the never-shown modal.
    host.key(Key::Named("Escape")).unwrap();
    // Present Revision 1 -> acknowledges Rev 1 and settles Rev 2 (now modal becomes open).
    host.frame().unwrap();
    assert_eq!(
        host.companion().open_modals,
        ["sure"],
        "modal opens once its revision is applied"
    );
    // Present Revision 2 so the modal is actually shown.
    host.frame().unwrap();

    // Focus a main-page control while the modal is open and press 'p'.
    // `live_focus()` is None (behind modal), so main-page `keydown` must not fire.
    let step_node = host.find("step").unwrap();
    host.set_focus(Some(step_node));
    host.keys_are(Keys::Keyboard);
    host.stroke("p", Held::default(), false).unwrap();
    host.frame().unwrap();
    assert_eq!(
        text(&host, "out"),
        "1:0",
        "main-page keydown handler fired behind open modal"
    );
}

#[test]
fn pointer_leave_clears_pressed_button_so_reentering_release_does_not_activate() {
    let src = r#"component App
  state clicks = 0
  action hit
    clicks = clicks + 1
  view
    box position="relative" width=200 height=120
      button "Hit" press=hit testId="hit" position="absolute" left=10 top=10 width=80 height=40
      text `${clicks}` testId="clicks" position="absolute" left=10 top=60
"#;
    let mut host = support::boot(src, (200, 120));
    host.pointer_down(30.0, 25.0).unwrap();
    host.pointer_leave();
    host.pointer_up(30.0, 25.0).unwrap();
    host.frame().unwrap();
    assert_eq!(
        text(&host, "clicks"),
        "0",
        "pointer_up after pointer_leave must not activate stale pressed button"
    );
}

#[test]
fn nested_scroller_reveal_subtracts_inner_scroll_offset_and_prunes_unmounted_fields() {
    let inner_rows: String = (1..=8)
        .map(|i| {
            format!(
                "          button \"Row {i}\" height=30 appearance=\"none\" testId=\"row-{i}\"\n"
            )
        })
        .collect();
    let src = format!(
        r#"component App
  state showField = true
  action revealLast
    scrollIntoView("row-8")
  action hideField
    showField = false
  view
    column width=240 height=220
      button "Reveal" press=revealLast aria-keyshortcuts="r" appearance="none" height=20 testId="rev"
      button "Hide" press=hideField aria-keyshortcuts="h" appearance="none" height=20 testId="hide"
      if showField
        input aria-label="Secret" height=24 testId="secret"
        scroll height=20 testId="ephemeral"
          text "A" height=20
          text "B" height=20
      scroll height=120 testId="outer"
        text "Top 1" height=30
        text "Top 2" height=30
        scroll height=60 testId="inner"
{inner_rows}        text "Bottom" height=60
"#
    );
    let mut host = support::boot(&src, (240, 220));
    host.keys_are(Keys::Keyboard);

    // Type into uncontrolled field and scroll an ephemeral scroller, then unmount both and
    // verify `typed` and `scroll` entries are pruned cleanly.
    let secret = host.find("secret").unwrap();
    host.enter(secret, "pw-123".into()).unwrap();
    host.frame().unwrap();
    let eph = host.find("ephemeral").unwrap();
    let eph_port = host
        .presented()
        .unwrap()
        .scrollers
        .iter()
        .find(|s| s.node == eph)
        .unwrap()
        .port;
    host.wheel(eph_port.x as f32 + 5.0, eph_port.y as f32 + 5.0, 10.0)
        .unwrap();
    host.frame().unwrap();
    assert_eq!(host.retained_counts(), (1, 1));
    let hide = host.find("hide").unwrap();
    host.press(hide).unwrap();
    host.frame().unwrap();
    assert!(host.find("secret").is_none());
    assert_eq!(
        host.retained_counts(),
        (0, 0),
        "unmounted field text and scroller offset must be pruned"
    );

    // Focus row-8 via Tab/focus inside nested scrollers: inner scrolls to show row-8, and outer aligns
    // to the scrolled inner position rather than overscrolling to Bottom.
    // Navigate via Tab down through Reveal, Hide, row-1..row-8 (10 tabs).
    for _ in 0..10 {
        host.stroke("Tab", Held::default(), false).unwrap();
        host.frame().unwrap();
    }
    let shown = host.presented().unwrap();
    let outer_id = host.find("outer").unwrap();
    let inner_id = host.find("inner").unwrap();
    let row8_id = host.find("row-8").unwrap();
    assert_eq!(host.focus(), Some(row8_id));
    let outer = shown.scrollers.iter().find(|s| s.node == outer_id).unwrap();
    let inner = shown.scrollers.iter().find(|s| s.node == inner_id).unwrap();
    let row8 = shown.controls.iter().find(|c| c.node == row8_id).unwrap();
    assert!(inner.offset > 0.0, "inner scroller moved: {inner:?}");
    assert_eq!(
        outer.offset, 0.0,
        "outer scroller must not overscroll when scrolled inner already places row-8 in outer port: outer={outer:?}, inner={inner:?}, row8={row8:?}"
    );
    assert_eq!(
        row8.rect.intersect(inner.port),
        row8.rect,
        "row-8 is visible inside inner port"
    );
    assert_eq!(
        row8.rect.intersect(outer.port),
        row8.rect,
        "row-8 is visible inside outer port"
    );
}

#[test]
fn frame_pill_radius_vertical_divider_and_picture_bounds() {
    // 1. Pill border-radius on a wide box must not overflow i32 in `fitted`.
    let mut wide = Frame::new(2600, 40, 0xffff_ffff);
    let wide_rect = Rect {
        x: 0,
        y: 0,
        w: 2600,
        h: 40,
    };
    wide.fill(
        wide_rect,
        [(999_999, 999_999); 4],
        Clip::to(wide_rect),
        0x1122_33ff,
    );
    assert_eq!(wide.pixel(1300, 20), Some(0xff11_2233));
    assert_eq!(
        wide.pixel(0, 0),
        Some(0xffff_ffff),
        "pill corner cut cleanly"
    );

    // 2. Vertical 1 px divider using only border-left (inner.w == 0) must render border-left color.
    let mut div = Frame::new(10, 10, 0xffff_ffff);
    let div_rect = Rect {
        x: 4,
        y: 1,
        w: 1,
        h: 8,
    };
    div.border(
        div_rect,
        SQUARE,
        [0, 0, 0, 1],
        [0, 0, 0, 0x0000_00ff],
        Clip::to(div.bounds()),
    );
    for y in 1..9 {
        assert_eq!(
            div.pixel(4, y),
            Some(0xff00_0000),
            "vertical border-left divider missing at row {y}"
        );
    }

    // Also check border-right-only vertical divider and border-bottom-only horizontal divider.
    let mut div_r = Frame::new(10, 10, 0xffff_ffff);
    div_r.border(
        div_rect,
        SQUARE,
        [0, 1, 0, 0],
        [0, 0xff00_00ff, 0, 0],
        Clip::to(div_r.bounds()),
    );
    assert_eq!(div_r.pixel(4, 4), Some(0xffff_0000));

    let mut div_b = Frame::new(10, 10, 0xffff_ffff);
    let h_rect = Rect {
        x: 1,
        y: 5,
        w: 8,
        h: 1,
    };
    div_b.border(
        h_rect,
        SQUARE,
        [0, 0, 1, 0],
        [0, 0, 0x0000_ffff, 0],
        Clip::to(div_b.bounds()),
    );
    assert_eq!(div_b.pixel(4, 5), Some(0xff00_00ff));

    // 3. `Frame::picture` rejects overflowing dimensions without panicking.
    let mut pic_frame = Frame::new(8, 8, 0xffff_ffff);
    let bad_pic = Picture {
        width: u32::MAX,
        height: 4,
        pixels: vec![0x00ff_00ff; 4],
    };
    pic_frame.picture(
        &bad_pic,
        Rect {
            x: 0,
            y: 0,
            w: 8,
            h: 8,
        },
        Clip::to(pic_frame.bounds()),
    );
    assert_eq!(pic_frame.pixel(0, 0), Some(0xffff_ffff));
}

#[test]
fn seeded_text_alignment_places_ink_in_the_requested_third() {
    for (align, third) in [("left", 0), ("center", 1), ("right", 2)] {
        let source = format!(
            r##"component App:
  view:
    text("X", width=120, height=32, text-align="{align}", color="#000000")
"##
        );
        let host = support::boot(&source, (120, 32));
        let frame = &host.presented().unwrap().frame;
        let ink = (0..120).find(|&x| (0..32).any(|y| frame.pixel(x, y) == Some(0xff00_0000)));
        assert_eq!(ink.map(|x| x / 40), Some(third), "{align}");
    }
}
