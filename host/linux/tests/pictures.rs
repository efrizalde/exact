//! Pictures an app gives for the scene's images (LLP 1231 D9).
mod support;
use exact_linux::{Host, Key, Picture};
use std::cell::RefCell;
use std::rc::Rc;

const PAGE: &str = r#"component App
  state shown = true
  action hide
    shown = false
  view
    column
      if shown
        image "scope" width=8 height=4 aria-label="Scope"
      button press=hide aria-keyshortcuts="x" appearance="none"
        text "Hide"
"#;

const BLACK: u32 = 0x0000_00ff;
const GREY: u32 = 0x8080_80ff;
const CLEAR: u32 = 0;

/// What the app has to give, and each source it was asked for.
#[derive(Default)]
struct Drawn {
    next: Option<Picture>,
    /// Given for every source asked, where set.
    repeat: Option<Picture>,
    asked: Vec<String>,
}

fn boot(page: &str) -> (Host, Rc<RefCell<Drawn>>) {
    let plan = contract::compile(page).unwrap_or_else(|e| panic!("{e:?}"));
    let mut host: Host = Host::boot(plan, "/", (), (), support::SMALL).unwrap();
    let drawn = Rc::new(RefCell::new(Drawn::default()));
    let app = drawn.clone();
    host.pictures_with(Box::new(move |source| {
        let mut drawn = app.borrow_mut();
        drawn.asked.push(source.to_string());
        drawn.repeat.clone().or_else(|| drawn.next.take())
    }));
    (host, drawn)
}

/// Four pixels by two: the image's box is eight by four, so each covers two by two.
fn picture(pixels: [u32; 8]) -> Picture {
    Picture {
        width: 4,
        height: 2,
        pixels: pixels.to_vec(),
    }
}

fn at(host: &mut Host, x: i32, y: i32) -> u32 {
    host.settle().unwrap();
    host.frame().unwrap().pixel(x, y).unwrap() & 0x00ff_ffff
}

#[test]
fn an_image_shows_the_picture_given_for_its_source() {
    let (mut host, drawn) = boot(PAGE);
    assert_eq!(drawn.borrow().asked, ["scope"]);
    assert_eq!(at(&mut host, 0, 0), 0xff_ffff, "no picture yet: the ground");
    drawn.borrow_mut().next = Some(picture([
        BLACK, GREY, CLEAR, BLACK, GREY, BLACK, BLACK, CLEAR,
    ]));
    let mut row = |y| [0, 1, 2, 3, 4, 5, 6, 7].map(|x| at(&mut host, x, y));
    let (black, grey, white) = (0x00_0000, 0x80_8080, 0xff_ffff);
    let top = [black, black, grey, grey, white, white, black, black];
    let bottom = [grey, grey, black, black, black, black, white, white];
    assert_eq!(row(0), top);
    assert_eq!(row(1), top, "each pixel covers two rows");
    assert_eq!(row(3), bottom);
    assert_eq!(at(&mut host, 8, 0), white, "outside the image");
}

#[test]
fn the_same_picture_fits_each_box_and_stays_inside_it() {
    let (mut host, drawn) = boot(
        r#"component App
  view
    column
      image "scope" width=4 height=4 object-fit="contain" aria-label="Contain"
      image "scope" width=2 height=2 object-fit="cover" aria-label="Cover"
      image "scope" width=8 height=6 object-fit="scale-down" aria-label="Scale down"
      image "scope" width=2 height=4 object-fit="none" aria-label="None"
      image "scope" width=2 height=1 object-fit="scale-down" aria-label="Shrink"
"#,
    );
    drawn.borrow_mut().next = Some(picture([
        GREY, BLACK, BLACK, GREY, GREY, BLACK, BLACK, GREY,
    ]));
    let (black, grey, white) = (0x00_0000, 0x80_8080, 0xff_ffff);
    host.settle().unwrap();
    let frame = host.frame().unwrap();
    let row = |y| [0, 1, 2, 3].map(|x| frame.pixel(x, y).unwrap() & 0x00ff_ffff);
    assert_eq!(row(0), [white; 4]);
    assert_eq!(row(1), [grey, black, black, grey]);
    assert_eq!(row(3), [white; 4]);
    assert_eq!(row(4), [black, black, white, white]);
    assert_eq!(row(8), [white, white, grey, black]);
    assert_eq!(row(12), [white; 4]);
    assert_eq!(row(13), [black, black, white, white]);
    assert_eq!(row(16), [grey, black, white, white]);
}

#[test]
fn picture_alpha_combines_with_each_box_and_its_parent() {
    let (mut host, drawn) = boot(
        r#"component App
  view
    column
      image "ink" width=4 height=2 opacity=0 aria-label="Hidden"
      column opacity=0.5
        image "ink" width=4 height=2 aria-label="Half"
        image "ink" width=4 height=2 opacity=0.5 aria-label="Quarter"
      image "ink" width=4 height=2 aria-label="Full"
"#,
    );
    drawn.borrow_mut().next = Some(picture([0x0000_0080; 8]));
    let pixels = [0, 2, 4, 6].map(|y| at(&mut host, 0, y));
    assert_eq!(pixels, [0xff_ffff, 0xbf_bfbf, 0xdf_dfdf, 0x7f_7f7f]);
}

#[test]
fn a_bad_picture_cannot_overflow_its_cover_box() {
    let (mut host, drawn) = boot(
        r#"component App
  view
    image "scope" width=4 height=4 object-fit="cover" aria-label="Cover"
"#,
    );
    drawn.borrow_mut().next = Some(Picture {
        width: u32::MAX,
        height: 1,
        pixels: vec![BLACK],
    });
    assert_eq!(at(&mut host, 0, 0), 0xff_ffff);
}

#[test]
fn a_new_picture_replaces_the_last_and_none_keeps_it() {
    let (mut host, drawn) = boot(PAGE);
    drawn.borrow_mut().next = Some(picture([BLACK; 8]));
    assert_eq!(at(&mut host, 0, 0), 0x00_0000);
    assert!(!host.stale());
    host.settle().unwrap();
    assert!(!host.stale(), "nothing new was given: no frame is due");
    assert_eq!(at(&mut host, 0, 0), 0x00_0000, "the last picture stays");
    drawn.borrow_mut().next = Some(picture([GREY; 8]));
    host.settle().unwrap();
    assert!(host.stale(), "a new picture is to be shown");
    assert_eq!(at(&mut host, 0, 0), 0x80_8080);
}

#[test]
fn a_picture_goes_with_its_image() {
    let (mut host, drawn) = boot(PAGE);
    drawn.borrow_mut().next = Some(picture([BLACK; 8]));
    assert_eq!(at(&mut host, 0, 0), 0x00_0000);
    host.key(Key::Named("x")).unwrap();
    host.frame().unwrap();
    let asked = drawn.borrow().asked.len();
    host.settle().unwrap();
    assert_eq!(drawn.borrow().asked.len(), asked, "no requests after hide");
}

/// The image was eight by four: a picture one pixel different must show, so a painter
/// that drew the first picture again is refused.
#[test]
fn seeded_a_picture_one_pixel_different_is_seen() {
    let (mut host, drawn) = boot(PAGE);
    drawn.borrow_mut().next = Some(picture([BLACK; 8]));
    host.settle().unwrap();
    let first = host.frame().unwrap().pixels.clone();
    let mut next = [BLACK; 8];
    next[7] = GREY;
    drawn.borrow_mut().next = Some(picture(next));
    host.settle().unwrap();
    let second = &host.frame().unwrap().pixels;
    let changed = first.iter().zip(second).filter(|(a, b)| a != b).count();
    assert_eq!(changed, 4, "one picture pixel covers two rows and columns");
}

#[test]
fn current_color_follows_each_image_through_a_change_of_ink() {
    let (mut host, drawn) = boot(
        r##"component App
  state next = false
  action change
    next = !next
  view
    column
      image "dot" width=8 height=4 color=(next ? "blue" : "red") -exact-tint-color="currentColor" testId="first"
      image "dot" width=8 height=4 color="light-dark(#222222, #eeeeee)" -exact-tint-color="currentColor" testId="second"
      image "photo" width=8 height=4 color="red" testId="photo"
      button press=change aria-keyshortcuts="x" appearance="none"
        text "Change"
"##,
    );
    let ink = |host: &Host| {
        ["first", "second", "photo"].map(|id| host.companion().nodes[&host.find(id).unwrap()].tint)
    };
    drawn.borrow_mut().repeat = Some(picture([GREY; 8]));
    let pair = Some([0x2222_22ff, 0xeeee_eeff]);
    // The tinted picture paints in its ink, not the provider's grey;
    // the untinted photo below it keeps its pixels.
    assert_eq!(at(&mut host, 0, 0), 0xff_0000);
    assert_eq!(at(&mut host, 0, 8), 0x80_8080, "the photo is untinted");
    assert_eq!(ink(&host), [Some([0xff00_00ff; 2]), pair, None]);
    host.key(Key::Named("x")).unwrap();
    assert_eq!(at(&mut host, 0, 0), 0x00_00ff, "the ink follows the change");
    assert_eq!(ink(&host), [Some([0x0000_ffff; 2]), pair, None]);
}

#[test]
fn a_symbol_paints_in_its_colour_not_the_providers_ink() {
    let (mut host, drawn) = boot(
        r##"component App
  view
    column color="#0000ff"
      image "symbol:heart" width=8 height=4 aria-label="Inherited"
      image "symbol:heart" width=8 height=4 color="#ff0000" aria-label="Authored"
      image "symbol:heart" width=8 height=4 color="light-dark(#222222, #eeeeee)" aria-label="Paired"
"##,
    );
    // The provider's neutral ink is coverage only.
    drawn.borrow_mut().next = Some(picture([GREY; 8]));
    assert_eq!(at(&mut host, 0, 0), 0x00_00ff, "inherited colour");
    assert_eq!(at(&mut host, 0, 4), 0xff_0000, "authored colour");
    assert_eq!(at(&mut host, 0, 8), 0x22_2222, "light side of the pair");
}

/// The vector provider is asked per mounted root with its scheme
/// and resolved paint rows, and asked again when a bound colour
/// changes, so the new picture repaints: the drawing follows its
/// node's colour like a symbol's tint, not a fixed ink.
#[test]
fn inline_svg_rows_follow_bound_colour_and_scheme() {
    let (mut host, _drawn) = boot(
        r##"component App
  state next = false
  action change
    next = !next
  view
    column
      svg width=8 height=4 viewBox="0 0 8 4" color=(next ? "blue" : "red")
        rect width=8 height=4 fill="currentColor"
      column color-scheme="dark"
        svg width=8 height=4 viewBox="0 0 8 4" color="light-dark(#222222, #eeeeee)"
          rect width=8 height=4 fill="currentColor"
      button press=change aria-keyshortcuts="x" appearance="none"
        text "Change"
"##,
    );
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    host.vectors_with(Box::new(move |site, dark, rows| {
        let root = rows.iter().find(|row| row.site == site)?;
        seen.borrow_mut().push((dark, root.current, rows.len()));
        let (_, light, night) = root.current;
        Some(picture([if dark { night } else { light }; 8]))
    }));
    assert_eq!(at(&mut host, 0, 0), 0xff_0000, "bound colour, light scheme");
    assert_eq!(
        at(&mut host, 0, 4),
        0xee_eeee,
        "dark scheme reads the dark side"
    );
    assert!(
        asked
            .borrow()
            .iter()
            .any(|(dark, _, parts)| !dark && *parts >= 2),
        "the root and its part rows are asked together: {:?}",
        asked.borrow()
    );
    assert!(
        asked.borrow().iter().any(|(dark, _, _)| *dark),
        "the dark root is asked as dark: {:?}",
        asked.borrow()
    );
    host.key(Key::Named("x")).unwrap();
    assert_eq!(
        at(&mut host, 0, 0),
        0x00_00ff,
        "the bound colour change repaints"
    );
    assert_eq!(at(&mut host, 0, 4), 0xee_eeee, "the paired colour stays");
}
