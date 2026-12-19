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

#[test]
fn seeded_backdrop_follows_the_visible_node_before_tint_and_ink() {
    use exact_linux::paint::{paint, paint_native, Surface};

    let size = (16, 10);
    let host = support::boot(
        r##"component App:
  view:
    column width=16 height=10 background-color="#101820":
      column position="absolute" left=3 top=2 width=10 height=6 overflow="hidden" border-radius=2:
        column position="absolute" left=-3 top=-2 width=16 height=10 testId="material" pointer-events="none"
        column position="absolute" left=0 top=0 width=10 height=5 background-color="light-dark(#804020, #204080)" opacity=0.5
        column position="absolute" left=2 top=1 width=2 height=3 background-color="#00ff00" tabindex=0
        column position="absolute" left=5 top=1 width=2 height=3 background-color="#400000" opacity=0.5
"##,
        size,
    );
    let view = host.view();
    let opaque = paint(&view);
    let marker = host.find("material").unwrap();
    let draw =
        |backdrop, dark| paint_native(&view, Surface { backdrop, dark }, &mut |_, _, _| false);
    assert_eq!(draw(None, false).frame, opaque.frame);
    assert_eq!(draw(Some(u32::MAX), false).frame, opaque.frame);
    assert!(opaque.frame.pixels.iter().all(|p| p >> 24 == 255));
    let light = draw(Some(marker), false);
    assert_eq!(light.visited, opaque.visited);
    assert_eq!(light.controls, opaque.controls);
    assert_eq!(light.controls.len(), 1);
    assert_eq!(light.frame.pixel(2, 4), Some(0xff10_1820));
    assert_eq!(light.frame.pixel(3, 2), Some(0xff10_1820));
    assert_eq!(light.frame.pixel(6, 7), Some(0));
    assert_eq!(light.frame.pixel(4, 4), Some(0x8040_2010));
    assert_eq!(light.frame.pixel(8, 4), Some(0xc040_1008));
    assert_eq!(light.frame.pixel(5, 4), Some(0xff00_ff00));
    assert_eq!(
        draw(Some(marker), true).frame.pixel(4, 4),
        Some(0x8010_2040)
    );
}

#[test]
fn seeded_backdrop_can_cover_the_whole_window_and_preserves_premultiplied_focus() {
    use exact_linux::paint::{paint_native, Surface, View};

    let size = (8, 4);
    let host = support::boot(
        r##"component App:
  view:
    column width=8 height=4 testId="material":
      column width=4 height=4 opacity=0.5 background-color="#804020" testId="focused"
"##,
        size,
    );
    let view = View {
        focus: host.find("focused"),
        ..host.view()
    };
    let painted = paint_native(
        &view,
        Surface {
            backdrop: host.find("material"),
            dark: false,
        },
        &mut |_, _, _| false,
    );
    assert_eq!(painted.frame.pixel(7, 3), Some(0));
    assert_eq!(painted.frame.pixel(0, 0), Some(0x8040_6070));
    let tile = Frame {
        width: 1,
        height: 1,
        pixels: vec![0x8040_6070],
    };
    assert_eq!(tile.scaled(2).pixels, [0x8040_6070; 4]);
}

#[test]
fn seeded_backdrop_matches_two_opaque_mattes_for_text_and_translucent_layers() {
    use exact_linux::paint::{paint_native, Surface, View};
    use std::collections::HashMap;

    let size = (80, 36);
    let host = support::boot(
        r##"component App:
  view:
    column width=80 height=36 background-color="#ff00ff":
      column position="absolute" inset=0 testId="material"
      column position="absolute" inset=0 opacity=0.5 background-color="light-dark(#eaeaea,#303030)"
      text "AB" position="absolute" left=4 top=4 color="light-dark(#181818,#eeeeee)"
      column position="absolute" left=50 top=4 width=25 height=24 background-color="#cc0022"
"##,
        size,
    );
    let marker = host.find("material").unwrap();
    let mut companion = host.companion().clone();
    companion.nodes.entry(marker).or_default().image_source = Some("matte".into());
    for dark in [false, true] {
        let render = |backdrop, pictures: &HashMap<String, Picture>| {
            paint_native(
                &View {
                    companion: &companion,
                    pictures,
                    ..host.view()
                },
                Surface { backdrop, dark },
                &mut |_, _, _| false,
            )
        };
        let matte = |rgba| {
            render(
                None,
                &HashMap::from([(
                    "matte".into(),
                    Picture {
                        width: 1,
                        height: 1,
                        pixels: vec![rgba],
                    },
                )]),
            )
        };
        let black = matte(0x0000_00ff);
        let white = matte(0xffff_ffff);
        let one = render(Some(marker), &HashMap::new());
        assert_eq!(one.visited, black.visited);
        assert_eq!(one.frame.pixel(54, 7), Some(0xffcc_0022));
        assert!(one
            .frame
            .pixels
            .contains(&if dark { 0xffee_eeee } else { 0xff18_1818 }));
        for ((actual, low), high) in one
            .frame
            .pixels
            .iter()
            .zip(black.frame.pixels)
            .zip(white.frame.pixels)
        {
            assert_eq!(actual & 0x00ff_ffff, low & 0x00ff_ffff);
            let missing = 255 - (actual >> 24);
            for shift in [0, 8, 16] {
                let delta = ((high >> shift) & 255) - ((low >> shift) & 255);
                assert!(missing.abs_diff(delta) <= 1);
            }
        }
    }
}

#[test]
fn seeded_native_labels_see_the_scaled_backdrop_and_dark_role_colours() {
    use exact_linux::frame::Grid;
    use exact_linux::paint::{paint_native, Label, Native, Quad, Surface, View};

    struct Labels(usize);
    impl Native for Labels {
        fn grid(&self) -> Grid {
            Grid::new((4, 4), (5, 5))
        }

        fn label(
            &mut self,
            _: &View<'_>,
            frame: &mut Frame,
            label: Label<'_>,
            batch: &mut Option<&mut Vec<Quad>>,
        ) -> bool {
            self.0 += 1;
            assert!(batch.is_none());
            assert_eq!(label.ink, 0xffff_ffff);
            assert_eq!(frame.pixel(9, 10), Some(0xff12_1212));
            assert_eq!(frame.pixel(10, 10), Some(0));
            frame.fill(
                self.grid().rect(label.rect),
                SQUARE,
                Clip::to(frame.bounds()),
                label.ink,
            );
            true
        }
    }
    let size = (80, 32);
    let host = support::boot(
        r##"component App:
  view:
    column width=80 height=32 background-color="Canvas":
      column position="absolute" left=8 top=0 height=32 width=72 testId="background"
      text "Title" color="CanvasText" position="absolute" left=12 top=0 width=44 height=32
      column position="absolute" left=20 top=0 width=4 height=32 background-color="light-dark(#abcdef,#123456)"
"##,
        size,
    );
    let mut labels = Labels(0);
    let result = paint_native(
        &host.view(),
        Surface {
            backdrop: host.find("background"),
            dark: true,
        },
        &mut labels,
    );
    assert_eq!(labels.0, 1);
    assert_eq!(result.frame.pixel(15, 10), Some(0xffff_ffff));
    assert_eq!(result.frame.pixel(25, 10), Some(0xff12_3456));
}

#[test]
fn seeded_dark_panel_keeps_ink_and_targets_visible_over_the_backdrop() {
    use exact_linux::paint::{paint_native, Surface};

    let host = support::boot(
        r##"component App:
  view:
    column width=16 height=20 testId="material":
      column position="relative" width=16 height=10:
        box width=8 height=10 background-color="#ff0000" tabindex=0
        box position="absolute" inset=0 z-index=2 background-color="light-dark(#0000ff,#0000ff80)"
      column position="relative" width=16 height=10 color-scheme="light":
        box width=8 height=10 background-color="#ff0000" tabindex=0
        box position="absolute" inset=0 z-index=2 background-color="light-dark(#0000ff,#0000ff80)"
"##,
        (16, 20),
    );
    let draw = |dark| {
        let surface = Surface {
            backdrop: host.find("material"),
            dark,
        };
        paint_native(&host.view(), surface, &mut |_, _, _| false)
    };
    let light = draw(false);
    assert_eq!(light.frame.pixel(4, 4), Some(0xff00_00ff));
    assert!(light.controls.is_empty());
    let dark = draw(true);
    assert_eq!(dark.frame.pixel(12, 4), Some(0x8000_0080));
    assert_eq!(dark.frame.pixel(4, 14), Some(0xff00_00ff));
    assert_eq!(
        (dark.frame.pixel(4, 4), dark.controls.len()),
        (Some(0xff7f_0080), 1)
    );
    assert_eq!(dark.controls[0].rect.y, 0);
}
