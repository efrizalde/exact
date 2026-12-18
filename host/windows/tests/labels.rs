use exact_windows::Program;

const BLOCKS: &str = r##"component App:
  view:
    column(width=360, height=48, position="relative", overflow="hidden", background-color="#ffffff", border-radius=0):
      text("██████████████████", position="absolute", left=-3, top=-20, width=900, font-size=72, opacity=0.5, color="#ff0000")
      box(position="absolute", left=92, top=0, width=22, height=48, background-color="#0000ff")
"##;

fn program() -> Program {
    compile(include_str!("labels.contract"))
}

fn compile(source: &str) -> Program {
    let plan = contract::compile(source).unwrap();
    Program::decode(&plan.encode(), "/").unwrap()
}

#[test]
fn multilingual_plan_is_admitted() {
    program();
    compile(BLOCKS);
}

#[test]
fn seeded_physical_clicks_hit_the_painted_cell() {
    use display::{frame::Grid, Rect};
    for (size, pixels) in [
        ((320, 240), (400, 300)),
        ((321, 239), (401, 299)),
        ((320, 240), (480, 360)),
        ((320, 240), (640, 480)),
    ] {
        let grid = Grid::new(size, pixels);
        for i in 0..size.0.max(size.1) as i32 {
            let r = grid.rect(Rect {
                x: i,
                y: i,
                w: 1,
                h: 1,
            });
            for x in r.x..r.x + r.w {
                assert_eq!(grid.logical(x, 0).0, i as f32);
            }
            for y in r.y..r.y + r.h {
                assert_eq!(grid.logical(0, y).1, i as f32);
            }
        }
        assert_eq!(grid.logical(-1, -1), (-1., -1.));
        assert_eq!(
            grid.logical(pixels.0 as i32, pixels.1 as i32),
            (size.0 as f32, size.1 as f32)
        );
    }
}

#[cfg(all(windows, feature = "directwrite"))]
mod native {
    use super::{compile, program, BLOCKS};
    use exact_windows::{Display, Frame, Input::*};

    fn colored(frame: &Frame) -> bool {
        frame.pixels.iter().any(|pixel| {
            let [_, r, g, b] = pixel.to_be_bytes();
            r != g || g != b
        })
    }

    #[test]
    fn seeded_color_glyph_and_click_after_reflow() {
        let open = |plan: &_| Display::open(plan, (620, 460), 96, || {}).unwrap();
        let mut bitmap = open(&program());
        bitmap.dispatch(Expose, |f, _| Ok(f)).unwrap();
        assert!(!colored(&bitmap.host.presented().unwrap().frame));
        let mut display = open(&program().with_directwrite());
        let mut send = |input| {
            display.dispatch(input, |f, _| Ok(f)).unwrap();
            let image = display.host.presented().unwrap();
            assert!(colored(&image.frame), "lost the color globe");
            image.controls[0].rect
        };
        let wide = send(Expose);
        let narrow = send(Resize((360, 660), 144));
        assert!(narrow.y > wide.y);
        assert_eq!(send(Expose), narrow);
        let x = (narrow.x + 8) * 3 / 2;
        let y = (narrow.y + 8) * 3 / 2;
        send(Down(x, y));
        send(Up(x, y));
        assert_eq!(display.host.text("status").as_deref(), Some("أهلاً وسهلاً"));
    }

    fn render(source: &str) -> Frame {
        let program = compile(source).with_directwrite();
        let mut display = Display::open(&program, (372, 320), 96, || {}).unwrap();
        let mut shown = None;
        display
            .composed(
                display.targets().capture(Expose),
                None,
                |base, commands, _| {
                    assert!(commands.is_empty());
                    shown = Some(base.clone());
                    Ok((base, commands))
                },
            )
            .unwrap();
        shown.unwrap()
    }

    #[test]
    fn seeded_same_text_keeps_its_own_style_alignment_and_bounds() {
        let rows = [
            ("Ticket", 20, "left", 220, "#000000"),
            ("Ticket", 20, "right", 220, "#000000"),
            ("Ticket", 28, "right", 220, "#000000"),
            ("Ticket", 28, "right", 160, "#000000"),
            ("Ticket", 28, "right", 160, "#ff0000"),
            ("Guest", 28, "right", 160, "#ff0000"),
        ];
        let source = |first: usize| {
            let mut s = String::from("component App:\n  view:\n    column:\n");
            for &(text, size, align, width, color) in &rows[first..] {
                s.push_str(&format!(
                    "      text(\"{text}\", height=48, width={width}, font-size={size}, text-align=\"{align}\", color=\"{color}\")\n"
                ));
            }
            s
        };
        let full = render(&source(0));
        let line = 372 * 48;
        for i in 1..rows.len() {
            let fresh = render(&source(i));
            let expected = &fresh.pixels[..line];
            assert!(expected.iter().any(|&p| p != 0xffffffff));
            assert!(expected == &full.pixels[i * line..][..line], "row {i}");
        }
    }

    #[test]
    fn seeded_native_ink_respects_clip_opacity_and_paint_order() {
        let open = render(BLOCKS);
        let clipped = render(&BLOCKS.replace("border-radius=0", "border-radius=24"));
        let mut cut = 0;
        for y in 0..48 {
            for x in 0..360 {
                let before = open.pixel(x, y).unwrap();
                let after = clipped.pixel(x, y).unwrap();
                if (92..114).contains(&x) {
                    assert_eq!(after, 0xff0000ff);
                    continue;
                }
                if after != before {
                    assert_eq!(after, 0xffffffff);
                    assert!(!(24..336).contains(&x));
                    cut += 1;
                }
            }
        }
        assert!(cut > 40);
        for x in [8, 88, 120, 254, 255, 256, 257, 352] {
            let [alpha, red, green, blue] = clipped.pixel(x, 24).unwrap().to_be_bytes();
            assert_eq!((alpha, red, green), (255, 255, blue));
            assert!((126..=130).contains(&green), "column {x} has green {green}");
        }
        assert!(clipped
            .pixels
            .iter()
            .skip(48 * 372)
            .all(|&v| v == 0xffffffff));
    }

    #[test]
    fn seeded_native_label_and_title_each_reject_question_marks() {
        let source = include_str!("labels.contract");
        let actual = render(source);
        for (word, missing) in [("مرحبا", "?????"), ("שלום", "????")] {
            let replacement = render(&source.replace(word, missing));
            assert!(actual != replacement, "missing {word}");
        }
    }

    #[test]
    fn seeded_dpi_changes_repaint_from_layout_and_commit_on_success() {
        let program = compile(include_str!("tally.contract")).with_directwrite();
        let mut display = Display::open(&program, (320, 240), 96, || {}).unwrap();
        display.dispatch(Expose, |f, _| Ok(f)).unwrap();
        let first = display.host.presented().unwrap().clone();
        let button = first.controls[0].rect;
        let old = display
            .targets()
            .capture(Down(2 * (button.x + 8), 2 * (button.y + 8)));
        let lost = display.dispatch(Resize((400, 300), 120), |frame, dest| {
            assert_eq!(
                (frame.width, frame.height),
                dest,
                "stretched a logical bitmap"
            );
            Err("refuse frame".into())
        });
        assert_eq!(lost.unwrap_err(), "refuse frame");
        assert!(display.host.presented().unwrap().frame == first.frame);
        for (pixels, dpi) in [((400, 300), 120), ((480, 360), 144), ((640, 480), 192)] {
            let mut seen = 0;
            display
                .dispatch(Resize(pixels, dpi), |frame, dest| {
                    seen += 1;
                    assert_eq!(dest, pixels);
                    assert_eq!((frame.width, frame.height), pixels);
                    if dpi == 192 {
                        let scaled = first.frame.scaled(2);
                        let heading = 100 * frame.width as usize;
                        assert!(scaled.pixels[..heading] != frame.pixels[..heading]);
                        assert!(frame.pixels[..heading].iter().any(|p| *p != 0xffffffff));
                    }
                    Ok(frame)
                })
                .unwrap();
            assert_eq!(seen, 1);
            assert_eq!(display.host.presented().unwrap().controls, first.controls);
            display
                .dispatch(Resize(pixels, dpi), |_, _| panic!("duplicate scale"))
                .unwrap();
        }
        let high = display.host.presented().unwrap().frame.clone();
        display
            .dispatch(Expose, |frame, _| {
                assert!(frame == high);
                Ok(frame)
            })
            .unwrap();
        display.deliver(old, |f, _| Ok(f)).unwrap();
        display
            .dispatch(Up((button.x + 8) * 2, (button.y + 8) * 2), |f, _| Ok(f))
            .unwrap();
        assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
        for input in [
            Down(2 * (button.x + 12), 2 * (button.y + 10)),
            Up(2 * (button.x + 12), 2 * (button.y + 10)),
        ] {
            display.dispatch(input, |f, _| Ok(f)).unwrap();
        }
        assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
    }

    #[test]
    fn seeded_fractional_border_is_a_hit_and_focus_covers_the_title() {
        use exact_windows::Held;
        let source = include_str!("tally.contract").replace("padding=16", "padding=5");
        let program = compile(&source).with_directwrite();
        let mut display = Display::open(&program, (401, 299), 120, || {}).unwrap();
        display.dispatch(Expose, |f, _| Ok(f)).unwrap();
        assert_eq!(display.host.size(), (321, 239));
        let first = display.host.presented().unwrap();
        let button = first.controls[0].rect;
        assert_eq!(button.x, 5);
        let y = ((button.y + 24) * 299 + 119) / 239;
        let normal = first.frame.clone();
        assert_eq!((normal.width, normal.height), (401, 299));
        assert_eq!(normal.pixel(5, y), Some(0xffffffff));
        assert_eq!(normal.pixel(6, y), Some(0xff000000));
        display
            .dispatch(Stroke("Tab", Held::default(), false), |f, _| Ok(f))
            .unwrap();
        let focused = &display.host.presented().unwrap().frame;
        let mut title = 0;
        for x in 0..401 {
            let pixel = normal.pixel(x, y).unwrap();
            let diff = pixel ^ focused.pixel(x, y).unwrap();
            assert_eq!(diff, if (6..206).contains(&x) { 0xffffff } else { 0 });
            if (18..194).contains(&x) && pixel != 0xffffffff {
                title += 1;
            }
        }
        assert!(title > 0);
        for (x, expected) in [(5, "Total: 0"), (6, "Total: 1")] {
            for input in [Down(x, y), Up(x, y)] {
                display.dispatch(input, |f, _| Ok(f)).unwrap();
            }
            assert_eq!(display.host.text("total").as_deref(), Some(expected));
        }
    }

    #[test]
    fn seeded_scaled_tiles_keep_their_origin_under_a_clip() {
        let source = BLOCKS
            .replace("border-radius=0", "border-radius=24")
            .replace("width=360", "width=1440")
            .replace("width=900", "width=1800")
            .replace('█', "██");
        let program = compile(&source).with_directwrite();
        let mut display = Display::open(&program, (2196, 480), 144, || {}).unwrap();
        display
            .composed(
                display.targets().capture(Expose),
                None,
                |frame, commands, dest| {
                    assert_eq!((frame.width, frame.height), dest);
                    assert!(commands.is_empty());
                    assert_eq!(frame.pixel(1, 1), Some(0xffffffff));
                    for x in [
                        137, 138, 170, 171, 254, 255, 256, 257, 510, 511, 512, 513, 1022, 1023,
                        1024, 1025, 2046, 2047, 2048, 2049,
                    ] {
                        let [_, r, g, b] = frame.pixel(x, 36).unwrap().to_be_bytes();
                        if (138..171).contains(&x) {
                            assert_eq!([r, g, b], [0, 0, 255]);
                        } else {
                            assert!(
                                r == 255 && g == b && (126..=130).contains(&g),
                                "blank at {x}"
                            );
                        }
                    }
                    assert_eq!(frame.pixel(270, 72), Some(0xffffffff));
                    Ok((frame, commands))
                },
            )
            .unwrap();
    }
}
