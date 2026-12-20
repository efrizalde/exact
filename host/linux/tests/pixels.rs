//! This host's frames against the images exact2's CPU painter drew of the same pages
//! (`painted/tests/pixels/images.toml` says how each was drawn). The images come from
//! outside this host and outside the scene: a frame that repeats a mistake of either
//! still differs from them.
//!
//! exact2 antialiases an edge and this host does not, so the comparison is of what both
//! must agree on. Where exact2 drew a flat colour, one that fills a region of its image,
//! this host draws that colour. Where exact2 blended an edge, this host draws one of the
//! flat colours beside it.
use exact_linux::{Frame, Host};
use std::collections::HashMap;
use std::path::PathBuf;

const PAGES: [&str; 6] = [
    "border",
    "overlap",
    "clip",
    "round-clip",
    "hidden",
    "dashed",
];

/// Pages this host cannot draw as exact2 drew them, and what it lacks. A listed page
/// must differ; one that matches while listed fails until its entry is removed.
const AWAITED: [(&str, &str); 1] = [(
    "dashed",
    "a dashed border is drawn solid: the host does not break a side into dashes",
)];

/// A colour that fills this many pixels of exact2's image is flat; a blend along an
/// edge repeats far less.
const FLAT: usize = 16;
/// Two blends of the same colours may round one step apart in each of two stages.
const ROUNDING: i32 = 2;

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../painted/tests/pixels")
}

/// exact2's image of `page` at one device pixel a point, as `0xFFRRGGBB` pixels.
fn image(page: &str) -> (u32, u32, Vec<u32>) {
    let file = std::fs::File::open(directory().join(format!("{page}-1x.png"))).unwrap();
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut bytes).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    let pixel =
        |p: &[u8]| 0xff00_0000 | u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]);
    let pixels = bytes[..info.buffer_size()].chunks(4).map(pixel).collect();
    (info.width, info.height, pixels)
}

fn source(page: &str) -> String {
    std::fs::read_to_string(directory().join(format!("{page}.contract"))).unwrap()
}

fn painted(source: &str, size: (u32, u32)) -> Frame {
    let plan = contract::compile(source).unwrap_or_else(|e| panic!("{e:?}"));
    let mut host: Host = Host::boot(plan, "/", (), (), size).unwrap();
    host.frame().unwrap().clone()
}

fn close(a: u32, b: u32) -> bool {
    (0..3).all(|c| ((a >> (8 * c) & 0xff) as i32 - (b >> (8 * c) & 0xff) as i32).abs() <= ROUNDING)
}

/// Where a frame painted from `source` disagrees with exact2's image of `page`.
fn disagreements(source: &str, page: &str) -> Vec<(u32, u32)> {
    let (width, height, theirs) = image(page);
    let frame = painted(source, (width, height));
    let mut counts = HashMap::new();
    for pixel in &theirs {
        *counts.entry(*pixel).or_insert(0usize) += 1;
    }
    let flat = |pixel: u32| counts[&pixel] >= FLAT;
    let at = |x: u32, y: u32| theirs[(y * width + x) as usize];
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (mine, drawn) = (frame.pixels[(y * width + x) as usize], at(x, y));
            let beside = || {
                let columns = x.saturating_sub(1)..=(x + 1).min(width - 1);
                let rows = y.saturating_sub(1)..=(y + 1).min(height - 1);
                rows.flat_map(move |r| columns.clone().map(move |c| (c, r)))
            };
            let agrees = match flat(drawn) {
                true => close(mine, drawn),
                false => beside().any(|(c, r)| flat(at(c, r)) && close(mine, at(c, r))),
            };
            if !agrees {
                out.push((x, y));
            }
        }
    }
    out
}

#[test]
fn frames_agree_with_exact2s_cpu_painter() {
    for page in PAGES {
        let differ = disagreements(&source(page), page);
        match AWAITED.iter().find(|(awaited, _)| *awaited == page) {
            Some((_, lacks)) => assert!(
                !differ.is_empty(),
                "`{page}` now agrees with exact2's image; remove its awaited entry ({lacks})"
            ),
            None => assert!(
                differ.is_empty(),
                "`{page}` differs from exact2's image at {} pixels, first at {:?}",
                differ.len(),
                differ[0]
            ),
        }
    }
}

/// Each page drawn with one thing changed must be refused against the image of the page
/// as written: a border one pixel wider, a colour made opaque, a clip taken away, and a
/// corner squared.
#[test]
fn seeded_a_page_drawn_differently_is_refused() {
    let seeds = [
        ("border", "border-top-width=4", "border-top-width=5"),
        ("border", "border-left-width=10", "border-left-width=9"),
        ("overlap", "#2f6f9fb3", "#2f6f9fff"),
        ("overlap", "margin-left=24", "margin-left=25"),
        ("clip", "scroll width=40", "box width=40"),
        ("hidden", r#"overflow="hidden""#, r#"overflow="visible""#),
        ("round-clip", "border-radius=16", "border-radius=0"),
    ];
    for (page, written, seeded) in seeds {
        let page_source = source(page);
        assert!(page_source.contains(written), "`{page}` holds `{written}`");
        let differ = disagreements(&page_source.replace(written, seeded), page);
        assert!(
            !differ.is_empty(),
            "`{page}` with `{seeded}` for `{written}` was not refused"
        );
    }
}

/// A denser display is given each pixel as a square of its own (D12): no pixel of the
/// frame is blended with its neighbour.
#[test]
fn a_denser_display_shows_each_pixel_as_a_square() {
    let frame = painted(&source("round-clip"), (200, 120));
    let dense = frame.scaled(3);
    assert_eq!((dense.width, dense.height), (600, 360));
    for y in 0..360 {
        for x in 0..600 {
            assert_eq!(dense.pixel(x, y), frame.pixel(x / 3, y / 3), "at {x}, {y}");
        }
    }
    assert_eq!(frame.scaled(1).pixels, frame.pixels);
}

#[test]
fn seeded_distant_text_never_computes_pixels_outside_the_clip() {
    use exact_linux::frame::Clip;
    let mut paper = Frame::new(80, 48, 0xffffffff);
    let clip = Clip::to(paper.bounds().inset([5, 5, 5, 5]));
    let blank = paper.clone();
    for (x, y) in [(0, i32::MAX), (i32::MAX, 6), (i32::MAX, -48), (i32::MIN, 6)] {
        paper.text("Ticket 9", x, y, 2, clip, 0x123456ff);
        assert_eq!(paper, blank);
    }
}

#[test]
fn partially_clipped_lines_keep_their_visible_glyphs() {
    use exact_linux::frame::Clip;
    for scale in [1, 2, 3] {
        let blank = Frame::new(116, 66, 0xffffffff);
        let whole = Clip::to(blank.bounds());
        let inner = Clip::to(blank.bounds().inset([14, 20, 14, 17]));
        for y in [-6, 6, 30, 43, 52] {
            let draw = |clip| {
                let mut frame = blank.clone();
                frame.text("Ticket 9   Guests", -6, y, scale, clip, 0x123456ff);
                frame
            };
            let full = draw(whole);
            let clipped = draw(inner);
            for y in 0..66 {
                for x in 0..116 {
                    let expected = if inner.rect.contains(x, y) {
                        &full
                    } else {
                        &blank
                    };
                    assert_eq!(clipped.pixel(x, y), expected.pixel(x, y));
                }
            }
        }
    }
}

#[test]
fn seeded_opaque_text_agrees_with_individual_clipped_dots() {
    use exact_linux::font;
    use exact_linux::frame::{Clip, Rect, SQUARE};

    let area = Rect {
        x: 3,
        y: 1,
        w: 141,
        h: 29,
    };
    let text = "Guest 718 gJy AZ! ?";
    for round in [None, Some((area, [(14, 14); 4]))] {
        let clip = Clip { rect: area, round };
        // At -16 the G is hidden, but the last column of the e reaches the clip.
        for (x, y) in [(3, 1), (4, 11), (-5, -4), (60, 3), (-16, 1)] {
            for ink in [0x445566ff, 0x12345680] {
                let mut expected = Frame::new(147, 32, 0xbaf011ff);
                let mut actual = expected.clone();
                let mut pen = x;
                for c in text.chars() {
                    let (advance, rows) = font::glyph(c);
                    for (dy, bits) in rows.iter().enumerate() {
                        for dx in 0..16 {
                            if bits & (0x8000 >> dx) != 0 {
                                let dot = Rect {
                                    x: pen + dx,
                                    y: y + dy as i32,
                                    w: 1,
                                    h: 1,
                                };
                                expected.fill(dot, SQUARE, clip, ink);
                            }
                        }
                    }
                    pen += advance as i32;
                }
                actual.text(text, x, y, 1, clip, ink);
                assert!(
                    actual == expected,
                    "glyph mismatch at ({x}, {y}), {ink:x}, {round:?}"
                );
            }
        }
    }
}

#[test]
fn seeded_corner_cuts_match_pixel_centres() {
    use exact_linux::frame::{Clip, Rect};

    for (rx, ry) in [
        (1, 1),
        (17, 17),
        (35, 12),
        (12, 35),
        (128, 128),
        (129, 129),
        (129, 13),
        (13, 129),
        (13, 65536),
        (65536, 65536),
        (65536, 48000),
    ] {
        let rect = Rect {
            x: -rx,
            y: 0,
            w: 2 * rx,
            h: 2 * ry,
        };
        let clip = Clip {
            rect,
            round: Some((rect, [(rx, ry); 4])),
        };
        let mut above = clip;
        above.rect.y = -1;
        assert_eq!(above.columns(-1, -rx, rx), (0, 0));
        for y in 0..2 * ry {
            let (left, right) = clip.columns(y, -rx, rx);
            let inside = |x: i32| {
                let dx = i128::from(2 * x + 1) * i128::from(ry);
                let dy = i128::from(2 * (y - ry) + 1) * i128::from(rx);
                dx * dx + dy * dy <= (2 * i128::from(rx) * i128::from(ry)).pow(2)
            };
            assert!((0..=rx).contains(&right));
            assert_eq!(left, -right);
            assert!(!inside(right));
            assert!(right == 0 || inside(right - 1));
        }
    }
}

#[test]
fn seeded_fill_and_inversion_cover_the_same_centres() {
    use exact_linux::frame::{Clip, Rect, SQUARE};

    let area = Rect {
        x: 2,
        y: 3,
        w: 58,
        h: 45,
    };
    let paper = Frame::new(63, 52, 0x000000ff);
    for round in [None, Some((area, [(16, 16); 4]))] {
        let clip = Clip { rect: area, round };
        for radii in [
            SQUARE,
            [(18, 18); 4],
            [(55, 32); 4],
            [(7, 20), (11, 2), (18, 4), (3, 25)],
        ] {
            for (x, y, w, h) in [
                (-4, 8, 36, 36),
                (3, 4, 45, 37),
                (41, 28, 33, 33),
                (2, -7, 6, 9),
            ] {
                let rect = Rect { x, y, w, h };
                let mut expected = paper.clone();
                expected.invert(rect, radii, clip);
                let mut actual = paper.clone();
                actual.fill(rect, radii, clip, 0xffffffff);
                assert!(
                    actual == expected,
                    "fill mismatch at {rect:?} with {radii:?} and {clip:?}"
                );
            }
        }
    }
    // Losing a rounded corner must change the covered pixels.
    let mut square = paper.clone();
    let mut rounded = paper.clone();
    square.fill(area, SQUARE, Clip::to(area), 0xffffffff);
    rounded.invert(area, [(20, 20); 4], Clip::to(area));
    assert!(square != rounded);
}

#[test]
fn seeded_sibling_ranks_change_order_but_leave_ties_in_source_order() {
    let colours = |ranks: [&str; 3]| {
        let mut source = String::from("component App:\n  view:\n    box width=64 height=48:\n");
        for (rank, colour) in ranks.into_iter().zip(["ff0000", "00ff00", "0000ff"]) {
            source.push_str(&format!(
                "      box width=8 height=8 background-color=\"#{colour}\" {rank}\n"
            ));
        }
        let plan = contract::compile(&source).unwrap();
        let host: Host = Host::boot(plan, "/", (), (), (64, 48)).unwrap();
        let mut quads = Vec::new();
        host.stage_quads(Vec::new(), &mut quads);
        quads.into_iter().map(|q| q.rgba).collect::<Vec<_>>()
    };
    let high = "position=\"relative\" z-index=2";
    let [red, green, blue] = [0xff0000ff, 0x00ff00ff, 0x0000ffff];
    assert_eq!(colours([""; 3]), [red, green, blue]);
    assert_eq!(colours(["", high, high]), [red, green, blue]);
    assert_eq!(colours([high, "", high]), [green, red, blue]);
}

#[test]
fn seeded_compact_fill_matches_full_pixels_on_read_and_partial_paint() {
    use exact_linux::frame::{opaque, Clip, Rect, SQUARE};
    let mut compact = Frame {
        width: 19,
        height: 11,
        pixels: vec![opaque(0x884422ff)],
    };
    let mut full = Frame::new(19, 11, 0x884422ff);
    let bounds = full.bounds();
    let all = Clip::to(bounds);
    let sub = Rect {
        x: 2,
        y: 1,
        w: 13,
        h: 7,
    };
    let round = [(3, 3); 4];
    for frame in [&mut compact, &mut full] {
        frame.fill(bounds, SQUARE, all, 0x123456ff);
        frame.fill(sub, SQUARE, all, 0x12345600);
    }
    assert_eq!(compact.pixels, [0xff123456]);
    assert_eq!(compact.pixel(18, 10), full.pixel(18, 10));
    assert_eq!(compact.pixel(19, 10), None);
    assert_eq!(compact.scaled(2), full.scaled(2));
    assert_eq!(compact.ppm(), full.ppm());

    for (rect, radii, clip, rgba) in [
        (sub, SQUARE, all, 0xabcdef80),
        (bounds, SQUARE, all, 0xabcdef80),
        (bounds, SQUARE, Clip::to(sub), 0xabcdefff),
        (bounds, round, all, 0xabcdefff),
        (
            bounds,
            SQUARE,
            Clip {
                round: Some((bounds, round)),
                ..all
            },
            0xabcdefff,
        ),
    ] {
        let (mut a, mut b) = (compact.clone(), full.clone());
        a.fill(rect, radii, clip, rgba);
        b.fill(rect, radii, clip, rgba);
        assert_eq!(a, b);
    }
    compact.invert(sub, round, all);
    full.invert(sub, round, all);
    assert_eq!(compact, full);
}

#[test]
fn seeded_projected_circles_fit_before_clipping_and_preserve_empty_scrollers() {
    for (w, h, radius, fitted) in [(31, 18, 40, 9), (17, 30, 19, 8), (15, 19, 4, 4)] {
        let source = format!(
            r##"component App:
  view:
    column(width=32, height=56):
      column(width=29, height=32, position="relative", overflow="hidden"):
        box(position="absolute", left=-4, top=2, width={w}, height={h}, border-radius={radius}, background-color="#117799")
      scroll(width=22, height=18)
"##
        );
        let plan = contract::compile(&source).unwrap();
        let host = Host::boot(plan, "/", (), (), (32, 56)).unwrap();
        let expected = host.stage();
        let mut batch = Vec::new();
        let mut output = host.stage_static_layers::<true>(Vec::new(), &mut batch);
        assert_eq!(expected.scrollers.len(), 1);
        assert_eq!(output.scrollers, expected.scrollers);
        assert_eq!(batch.len(), 1);
        let mut fill = batch[0];
        assert_eq!(fill.radius, fitted);
        assert!(fill.clip.w < fill.rect.w);
        let mut square = output.frame.clone();
        fill.rasterize(&mut output.frame);
        fill.radius = 0;
        fill.rasterize(&mut square);
        assert!(square != expected.frame);
        assert!(output.frame == expected.frame);
    }
}

#[test]
fn seeded_sparse_fills_follow_their_nodes_across_a_rank_change() {
    let source = r##"component App:
  view:
    column width=64 height=64:
      box width=8 height=8 background-color="#102030"
      box width=8 height=8
      box width=8 height=8 position="relative" z-index=1 background-color="#203040"
      box width=8 height=8 background-color="#304050"
      view color-scheme="dark":
        box width=8 height=8 background-color="light-dark(#ffffff, #405060)"
      box width=8 height=8 background-color="#506070"
"##;
    let host: Host = Host::boot(contract::compile(source).unwrap(), "/", (), (), (64, 64)).unwrap();
    let mut quads = Vec::new();
    for _ in 0..2 {
        host.stage_layers::<true>(Vec::new(), &mut quads, |_| Default::default());
        let fills: Vec<_> = quads.iter().map(|q| q.rgba).collect();
        assert_eq!(
            fills,
            [0x102030ff, 0x304050ff, 0x405060ff, 0x506070ff, 0x203040ff]
        );
    }
}

#[test]
fn seeded_pixel_snap_preserves_half_steps_and_saturates() {
    use exact_linux::Rect;

    let below = f32::from_bits(0.5_f32.to_bits() - 1);
    // Adding half a pixel in single precision puts this value on the wrong side.
    assert_eq!((below + 0.5) as i32, 1);
    let check = |x: f32, y: f32, w: f32, h: f32| {
        let (left, top) = (x.round() as i32, y.round() as i32);
        let (right, bottom) = ((x + w).round() as i32, (y + h).round() as i32);
        assert_eq!(
            Rect::snap(x, y, w, h),
            Rect {
                x: left,
                y: top,
                w: right.saturating_sub(left).max(0),
                h: bottom.saturating_sub(top).max(0),
            },
            "{x:?} {y:?} {w:?} {h:?}"
        );
    };
    for value in [
        below,
        0.0,
        f32::from_bits(1),
        f32::MIN_POSITIVE,
        0.5,
        f32::from_bits(0.5_f32.to_bits() + 1),
        1.5,
        2.5,
        8_388_607.5,
        16_777_216.0,
        i32::MAX as f32,
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
    ] {
        check(value, -value, 0.5, 1.0);
        check(-value, value, value + value, -value);
        check(0.0, 0.0, value, -value);
    }
}

/// A field the author styled keeps that style in the presented frame: its
/// coloured ground is not painted over with the host's white, its frame is
/// the author's, and its text ink is the author's. What the author left
/// unsaid is still the host's plain white ground inside a plain frame, and
/// a frame the author drew around an uncoloured ground stays the author's.
/// Decoration marks take the side of `light-dark()` the authored ground
/// resolved in, so a dark composer's marks are its light colours.
#[test]
fn a_styled_field_paints_its_authored_ground_not_the_hosts_white() {
    let source = r##"decoration file color="light-dark(#0160bd, #8cc1f4)" background-color="light-dark(rgba(1, 105, 204, 0.10), rgba(51, 134, 214, 0.16))"
component App:
  state draft = "see @file.txt now"
  derive marks = TextDecorations(value=draft, spans=[TextDecorationSpan(name="file", start=4, end=13)])
  action editDraft(v: string):
    draft = v
  view:
    column width=140 height=356 padding=10 gap=8 background-color="#101418":
      textarea appearance="none" border="none" width=120 height=40 background-color="#223344" color="#eeeeee" placeholder="Message" aria-label="Composer"
      textarea width=120 height=40 background-color="#2a2f3a" border="1px solid #ff0000" border-radius=8 color="#eeeeee" aria-label="Editor"
      input width=120 height=40 aria-label="Plain"
      input width=120 height=40 border="2px solid #ff0000" aria-label="Framed"
      view color-scheme="dark":
        textarea appearance="none" border="none" width=120 height=40 background-color="light-dark(#ffffff, #223344)" color="light-dark(#000000, #eeeeee)" aria-label="Dark"
      textarea appearance="none" border="none" width=120 height=40 value=draft decorations=marks input=editDraft background-color="#ffffff" color="#111111" aria-label="Marked light"
      view color-scheme="dark":
        textarea appearance="none" border="none" width=120 height=40 value=draft decorations=marks input=editDraft background-color="light-dark(#ffffff, #223344)" color="light-dark(#111111, #eeeeee)" aria-label="Marked dark"
"##;
    let plan = contract::compile(source).unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (140, 356)).unwrap();
    let frame = host.frame().unwrap().clone();
    let fields: Vec<_> = host
        .presented()
        .unwrap()
        .controls
        .iter()
        .map(|control| control.rect)
        .collect();
    assert_eq!(fields.len(), 7, "{fields:?}");
    let interior = |rect: exact_linux::Rect| frame.pixel(rect.x + rect.w - 6, rect.y + rect.h - 6);
    let top = |rect: exact_linux::Rect| frame.pixel(rect.x + rect.w / 2, rect.y);
    // The composer: authored ground to its edges, no host frame, and the
    // placeholder written in the author's ink over that ground.
    assert_eq!(interior(fields[0]), Some(0xff22_3344));
    assert_eq!(top(fields[0]), Some(0xff22_3344));
    let placeholder_ink = (fields[0].x..fields[0].x + fields[0].w)
        .flat_map(|x| (fields[0].y..fields[0].y + fields[0].h).map(move |y| (x, y)))
        .filter_map(|(x, y)| frame.pixel(x, y))
        .any(|pixel| pixel != 0xff22_3344 && pixel != 0xffff_ffff);
    assert!(placeholder_ink, "placeholder ink over the authored ground");
    // The editor: authored ground, frame and rounded corner.
    assert_eq!(interior(fields[1]), Some(0xff2a_2f3a));
    assert_eq!(top(fields[1]), Some(0xffff_0000));
    assert_eq!(
        frame.pixel(fields[1].x, fields[1].y),
        Some(0xff10_1418),
        "the rounded corner shows what is behind the field"
    );
    // Unstyled: the host's plain white ground and frame.
    assert_eq!(interior(fields[2]), Some(0xffff_ffff));
    assert_eq!(top(fields[2]), Some(0xff00_0000));
    // Framed but uncoloured: plain ground inside the author's frame.
    assert_eq!(interior(fields[3]), Some(0xffff_ffff));
    assert_eq!(top(fields[3]), Some(0xffff_0000));
    // A dark scheme resolves the authored ground to its dark colour.
    assert_eq!(interior(fields[4]), Some(0xff22_3344));
    // The same marked draft in both schemes: each field's marks are
    // written in that scheme's side of the decoration's light-dark().
    let marked = |rect: exact_linux::Rect, colour: u32| {
        (rect.x..rect.x + rect.w)
            .flat_map(|x| (rect.y..rect.y + rect.h).map(move |y| (x, y)))
            .filter_map(|(x, y)| frame.pixel(x, y))
            .any(|pixel| pixel == colour)
    };
    assert!(
        marked(fields[5], 0xff01_60bd),
        "light marks on the light ground"
    );
    assert!(
        !marked(fields[5], 0xff8c_c1f4),
        "no dark marks on the light ground"
    );
    assert!(
        marked(fields[6], 0xff8c_c1f4),
        "dark marks on the dark ground"
    );
    assert!(
        !marked(fields[6], 0xff01_60bd),
        "no light marks on the dark ground"
    );
}

/// An indeterminate progress is a spinner, not a field: it paints dots in
/// its ink over the scene's ground and never the host's white box, so on
/// a dark ground it does not read as a solid white square. A valued
/// progress keeps the plain track and bar.
#[test]
fn an_indeterminate_progress_paints_dots_not_a_white_box() {
    let source = r##"component App:
  view:
    column width=80 height=80 padding=10 gap=10 background-color="#1e1e1e":
      progress width=18 height=18 color="#f1f0ea" aria-label="Working"
      progress width=40 height=10 value=0.5 aria-label="Half"
"##;
    let plan = contract::compile(source).unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (80, 80)).unwrap();
    let frame = host.frame().unwrap().clone();
    // Progress controls are not presented as fields; the scene
    // geometry is fixed, so read the two boxes where they were laid.
    let controls = [
        exact_linux::Rect {
            x: 10,
            y: 10,
            w: 18,
            h: 18,
        },
        exact_linux::Rect {
            x: 10,
            y: 38,
            w: 40,
            h: 10,
        },
    ];
    let pixels = |rect: exact_linux::Rect| {
        (rect.x..rect.x + rect.w)
            .flat_map(|x| (rect.y..rect.y + rect.h).map(move |y| (x, y)))
            .filter_map(|(x, y)| frame.pixel(x, y))
            .collect::<Vec<_>>()
    };
    let spinner = pixels(controls[0]);
    assert!(
        !spinner.contains(&0xffff_ffff),
        "no white box on the dark ground"
    );
    assert!(
        spinner.iter().any(|pixel| *pixel != 0xff1e_1e1e),
        "the dots paint in the ink"
    );
    assert!(
        spinner
            .iter()
            .filter(|pixel| **pixel == 0xff1e_1e1e)
            .count()
            > spinner.len() / 2,
        "the ground shows between the dots"
    );
    let bar = pixels(controls[1]);
    assert!(bar.contains(&0xffff_ffff), "the valued track stays plain");
    assert!(bar.contains(&0xff00_0000), "the valued bar fills in ink");
}

/// A native painter is offered each field in its authored face,
/// placeholder included, with the caret and selection it must
/// measure in that face. Declining is the bitmap strike's field.
#[test]
fn a_native_painter_is_offered_the_field_in_its_authored_face() {
    use exact_linux::paint::{Effect, Field, FieldStyle, Native, Quad, View};

    #[derive(Default)]
    struct Capture {
        fields: Vec<(String, FieldStyle, Option<usize>, Option<(usize, usize)>)>,
    }
    impl Native for Capture {
        fn field(
            &mut self,
            _view: &View<'_>,
            _frame: &mut Frame,
            field: Field<'_>,
            _batch: &mut Option<&mut Vec<Quad>>,
        ) -> bool {
            self.fields.push((
                field.text.to_owned(),
                field.style,
                field.caret,
                field.selection,
            ));
            true
        }
    }

    let source = r##"component App:
  state draft = "hello"
  action editDraft(v: string):
    draft = v
  view:
    column width=200 height=120 padding=10 gap=8:
      textarea value=draft input=editDraft placeholder="Message" aria-label="Composer" width=160 height=44 font-size="14px" line-height="20px"
      input aria-label="Plain" width=160 height=32
"##;
    let plan = contract::compile(source).unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (200, 120)).unwrap();
    host.frame().unwrap();
    let mut capture = Capture::default();
    host.stage_native(Vec::new(), &mut capture, |_| Effect::default());
    assert_eq!(capture.fields.len(), 2, "{:?}", capture.fields);
    let (text, style, caret, selection) = &capture.fields[0];
    assert_eq!(text, "hello");
    assert_eq!(style.size, 14., "authored size reaches the field");
    assert_eq!(style.line_height, Some(20.), "authored pitch reaches it");
    assert_eq!(*caret, None, "an unfocused field shows no caret");
    assert_eq!(*selection, None);

    // Focus the composer, select two characters: the offer carries
    // the caret and selection in character offsets.
    let rect = host.presented().unwrap().controls[0].rect;
    host.pointer_down((rect.x + 5) as f32, (rect.y + 5) as f32)
        .unwrap();
    host.pointer_up((rect.x + 5) as f32, (rect.y + 5) as f32)
        .unwrap();
    host.stroke(
        "ArrowRight",
        exact_linux::Held {
            shift: true,
            ..Default::default()
        },
        false,
    )
    .unwrap();
    host.stroke(
        "ArrowRight",
        exact_linux::Held {
            shift: true,
            ..Default::default()
        },
        false,
    )
    .unwrap();
    capture.fields.clear();
    host.stage_native(Vec::new(), &mut capture, |_| Effect::default());
    let (_, _, caret, selection) = &capture.fields[0];
    assert_eq!(*selection, Some((0, 2)), "{:?}", capture.fields);
    assert_eq!(*caret, Some(2));
}
