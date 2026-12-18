use super::{
    build, fs, json, prepare_native, root, walk_with_capture, Options, PathBuf, Result, Simulator,
};

fn source(fit: &str, paint: bool) -> PathBuf {
    let directory = root().join(format!(
        "target/navigation-phase/viewport-work-{fit}-{paint}"
    ));
    fs::create_dir_all(&directory).unwrap();
    let mut contract = String::from("routes nav\n  home \"/\"\n");
    for i in 1..8 {
        contract += &format!("{}r{i} \"/r{i}\"\n", "  ".repeat(i + 1));
    }
    let viewport = if fit.is_empty() {
        String::new()
    } else {
        format!(" viewport-fit=\"{fit}\"")
    };
    let fill = if paint {
        " background-color=\"#f4d5a2\""
    } else {
        ""
    };
    contract += &format!(
        r#"component App
  view
    main width="100%" height="100%"{viewport}{fill}
      for entry in stack(nav) key=entry.id
        column navigationBack="" width="100%" height="100%" position="absolute" inset=0
          column navigationKey=`${{entry.id}}` navigationBar="none" width="100%" height="100%"
            text entry.name
      for item in [1, 2, 3, 4, 5, 6, 7, 8] key=item
        column width=1 height=1 position="absolute"
"#
    );
    let path = directory.join("app.contract");
    fs::write(&path, contract).unwrap();
    fs::copy(
        root().join("apps/hello/app.json"),
        directory.join("app.json"),
    )
    .unwrap();
    path
}

#[test]
#[ignore = "counts cover flag reads in UIKit at one and eight placed outlets"]
fn viewport_cover_reads_follow_placed_outlets() -> Result<()> {
    prepare_native()?;
    let mut device = Simulator::named(&format!("viewport-work-{}", std::process::id()))?;
    let mut failures = Vec::new();
    for fit in ["", "auto", "cover"] {
        for paint in [false, true] {
            let source = source(fit, paint);
            let mut counterpart = Vec::new();
            for development in [true, false] {
                let app = format!("viewport-work-{fit}-{paint}");
                let product = build::build_app_from(
                    Options {
                        simulator: true,
                        development,
                        reference: false,
                    },
                    &app,
                    &source,
                )?;
                let mut visible = Vec::new();
                for (cold, live, sizes) in [("/", "/r7", [1, 2]), ("/r7", "/", [2, 1])] {
                    let mut steps = vec![json!({"open":live})];
                    if development {
                        steps.extend(
                            [1, 8].map(|n| json!({"measure-viewport-outlets":n.to_string()})),
                        );
                    }
                    let seeds = if development && !fit.is_empty() {
                        &["", "repeats-cover-read"][..]
                    } else {
                        &[""]
                    };
                    for seed in seeds {
                        let row = walk_with_capture(
                            &mut device,
                            &product,
                            cold,
                            &steps,
                            seed,
                            &["--viewport-cover-work", "yes"],
                            |_, _, _, _, _| Ok(None),
                        )?;
                        let states = row["walk"].as_array().unwrap();
                        for (state, size) in states.iter().zip(sizes) {
                            let context = format!("fit={fit:?} paint={paint} development={development} {cold}->{live} outlets={size} seed={seed:?}");
                            let outlets = state["outlets"].as_u64();
                            if outlets != Some(size) || !state["stack"]["frame"].is_array() {
                                failures.push(format!("{context}: wanted {size} mounted outlets and a frame, got {outlets:?} and {}", state["stack"]));
                            }
                            if seed.is_empty() {
                                let frame = &state["stack"]["frame"];
                                let viewport = &row["sessions"][0]["viewport"];
                                if fit == "cover" && frame != viewport {
                                    failures.push(format!(
                                        "{context}: stack frame {frame}, assigned {viewport}"
                                    ));
                                }
                                visible.push(frame.clone());
                            }
                            if development {
                                let work = |name| state["work"][name].as_u64().unwrap_or(0);
                                let placed = work("placed-outlets");
                                let reads = work("cover-flag-reads");
                                let expected = if fit.is_empty() { 0 } else { placed };
                                eprintln!(
                                    "{context}: {reads} reads / {placed} placements, {} ms",
                                    state["milliseconds"]
                                );
                                if placed < size || (reads <= expected) != seed.is_empty() {
                                    failures.push(format!("{context}: {reads} cover-flag reads and {placed} placements, bound {expected}"));
                                }
                                if !seed.is_empty() && reads > expected {
                                    eprintln!(
                                        "{context}: refused by cover-flag read bound {expected}"
                                    );
                                }
                            }
                        }
                        if development {
                            for (state, size) in states[2..].iter().zip([1, 8]) {
                                let sample = &state["viewport-work"];
                                let placed = sample["placed-outlets"].as_u64();
                                let reads = sample["cover-flag-reads"].as_u64();
                                let bound = if fit.is_empty() { 0 } else { size };
                                eprintln!("fit={fit:?} paint={paint} {cold}->{live} seed={seed:?}: {sample}");
                                if placed != Some(size)
                                    || reads.is_none_or(|n| (n <= bound) != seed.is_empty())
                                {
                                    failures.push(format!("fit={fit:?} paint={paint} {cold}->{live} seed={seed:?}: wanted {size} placements, read bound {bound}; got {sample}"));
                                }
                            }
                        }
                    }
                }
                if visible.len() != 4 || visible[0] != visible[3] || visible[1] != visible[2] {
                    failures.push(format!("fit={fit:?} paint={paint} development={development}: cold and live frames {visible:?}"));
                }
                if development {
                    counterpart = visible;
                } else if visible != counterpart {
                    failures.push(format!("fit={fit:?} paint={paint}: release frames {visible:?}, development frames {counterpart:?}"));
                }
            }
        }
    }
    device.delete()?;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

#[test]
#[ignore = "checks the window and sheet controller preferences on an owned simulator"]
fn system_bars_follow_the_visible_route_and_presentation() -> Result<()> {
    prepare_native()?;
    let scoped = include_str!("system_bars.contract");
    // A local colour scheme selects scene admission. Exercise the plain native link too.
    let plain = scoped.replace(
        r#"color-scheme="dark" status-bar-style="auto""#,
        r#"status-bar-style="light-content""#,
    );
    assert_ne!(plain, scoped);
    let mut device = Simulator::named(&format!("system-bars-{}", std::process::id()))?;
    let result = check_bars(&mut device, "system-bars", &plain)
        .and_then(|_| check_bars(&mut device, "system-bars-scoped", scoped));
    device.delete()?;
    result
}

fn follows_guide(tops: &[[f64; 2]], end: f64) -> bool {
    tops.last()
        .is_some_and(|[guide, _]| (guide - end).abs() < 0.5)
        && tops
            .iter()
            .all(|[guide, button]| (guide - button).abs() < 0.5)
}

#[test]
fn status_bar_samples_refuse_a_late_or_missing_move() {
    assert!(follows_guide(&[[20., 20.], [0., 0.]], 0.));
    assert!(follows_guide(&[[62., 62.]], 62.));
    assert!(!follows_guide(&[[20., 20.], [0., 20.], [0., 0.]], 0.));
    assert!(!follows_guide(&[[0., 0.], [20., 0.], [20., 20.]], 20.));
    assert!(!follows_guide(&[[20., 20.]], 0.));
    assert!(!follows_guide(&[], 20.));
}

fn check_bars(device: &mut Simulator, app: &str, contract: &str) -> Result<()> {
    let dir = root().join("target/navigation-phase").join(app);
    fs::create_dir_all(&dir).unwrap();
    let source = dir.join("app.contract");
    fs::write(&source, contract).unwrap();
    fs::copy(root().join("apps/hello/app.json"), dir.join("app.json")).unwrap();
    let product = build::build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        app,
        &source,
    )?;
    let toggle = json!({"press":"Toggle","check-safe-top":"Detail","wait-for-clock":"yes"});
    let steps = [
        toggle.clone(),
        toggle,
        json!({"press":"Detail"}),
        json!({"press":"Sheet"}),
        json!({"press":"Close"}),
        json!({"press":"Home"}),
    ];
    let record = walk_with_capture(device, &product, "/", &steps, "", &[], |_, _, _, _, _| {
        Ok(None)
    })?;
    let states = record["walk"].as_array().unwrap();
    // UIKit raw values for darkContent and lightContent.
    let (dark, light) = (3, 1);
    let expected = [dark, light, dark, light, light, light, dark];
    assert_eq!(states.len(), expected.len());
    let visible = |index: usize, name: &str| -> [f64; 4] {
        let frame = &states[index]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["text"] == name && item["shown"] == true)
            .unwrap_or_else(|| panic!("{app} step {index}: {name} not visible"))["frame"];
        serde_json::from_value(frame.clone()).unwrap()
    };
    let check = |i, guide: &super::Value, top, bottom| {
        let [x, y, w, h]: [f64; 4] = serde_json::from_value(guide.clone()).unwrap();
        let first = visible(i, top);
        let last = visible(i, bottom);
        assert!(w > 0. && h > 0.);
        for [left, _, width, _] in [first, last] {
            assert!(
                (left - x).abs() < 0.5 && (left + width - x - w).abs() < 0.5,
                "{app} step {i}: {top}/{bottom} sides {first:?} {last:?} vs {guide}"
            );
        }
        assert!(
            (first[1] - y).abs() < 0.5 && (last[1] + last[3] - y - h).abs() < 0.5,
            "{app} step {i}: {top}/{bottom} edges {first:?} {last:?} vs {guide}"
        );
    };
    for i in [0, 1, 2, 6] {
        check(i, &states[i]["stack"]["contentFrame"], "Detail", "Toggle");
    }
    for i in [3, 4, 5] {
        check(i, &states[i]["stack"]["contentFrame"], "Sheet", "Home");
    }
    check(4, &states[4]["sheetContentFrame"], "In sheet", "Close");
    // The walk records the transition on the checkpoint before the tap.
    for i in 0..2 {
        let tops: Vec<[f64; 2]> = serde_json::from_value(states[i]["safeTops"].clone()).unwrap();
        let stack = &states[i + 1]["stack"];
        let end = stack["contentFrame"][1].as_f64().unwrap() - stack["frame"][1].as_f64().unwrap();
        assert!(
            follows_guide(&tops, end),
            "{app} toggle {i}: guide and button {tops:?}, final guide {end}"
        );
    }
    for label in ["Detail", "Toggle"] {
        let home = visible(0, label);
        assert_eq!(visible(2, label), home, "restoring the bars moved {label}");
        assert_eq!(visible(6, label), home, "returning home moved {label}");
    }
    for (i, (state, style)) in states.iter().zip(expected).enumerate() {
        assert_eq!(state["refusal"], "", "step {i}");
        assert_eq!(state["statusStyle"], style, "step {i}");
        assert_eq!(state["barsHidden"], i == 1, "step {i}");
        assert_eq!(
            state["sheetBarsHidden"].as_bool(),
            (i == 4).then_some(true),
            "step {i}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "checks the mounted Duo Lab scroll view and controller on a simulator"]
fn duo_scroll_policies_follow_the_controller_guide() -> Result<()> {
    let product = build::build_app(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "duo-lab",
    )?;
    let route = "/safe-areas/scroll-policies";
    // Button, UIKit adjustment raw value, authored margin, automatic indicators.
    let samples = [
        ("launch", 0, 0., true),
        ("never", 2, 0., true),
        ("Add 20 points per edge", 2, 20., true),
        ("Indicators automatic", 2, 20., false),
        ("always", 3, 20., false),
        ("Indicators fixed", 3, 20., true),
        ("scrollable-axes", 1, 20., true),
        ("Indicators automatic", 1, 20., false),
        ("automatic", 0, 20., false),
        ("Indicators fixed", 0, 20., true),
        ("Add 20 points per edge", 0, 0., true),
    ];
    let steps: Vec<_> = samples[1..]
        .iter()
        .map(|(label, ..)| json!({"press": label}))
        .collect();
    let mut device = Simulator::named(&format!(
        "fs-ios-duo-safe-area-parity-{}",
        std::process::id()
    ))?;
    let record = super::walk(&mut device, &product, route, &steps, "");
    device.delete()?;
    let record = record?;
    let states = record["walk"].as_array().unwrap();
    assert_eq!(states.len(), samples.len());
    for (state, (button, mode, extra, automatic)) in states.iter().zip(samples) {
        assert_eq!(state["url"], route);
        let port: ContentScroll = serde_json::from_value(state["contentScroll"].clone()).unwrap();
        let guide = serde_json::from_value(state["stack"]["contentFrame"].clone()).unwrap();
        let page = serde_json::from_value(state["stack"]["frame"].clone()).unwrap();
        eprintln!("{button} guide {guide:?}, {port:?}");
        assert_eq!(port.mode, mode, "{button}");
        assert_eq!(port.automatic, automatic, "{button}");
        assert_eq!(port.vertical, [0., 0.], "{button}");
        assert!(
            port.follows_guide(page, guide, extra),
            "{button}: {page:?} {guide:?} {port:?}"
        );
        assert!(
            state["labels"].as_array().unwrap().iter().any(|label| {
                label["text"] == "as expected"
                    && label["shown"] == true
                    && label["ink"].as_u64().unwrap_or(0) > 0
            }),
            "{button}: missing visible verdict"
        );
    }
    Ok(())
}

#[derive(Debug, serde::Deserialize)]
struct ContentScroll {
    frame: [f64; 4],
    adjusted: [f64; 2],
    offset: f64,
    mode: u8,
    automatic: bool,
    vertical: [f64; 2],
}

impl ContentScroll {
    fn follows_guide(
        &self,
        [_, page_top, _, page_height]: [f64; 4],
        [_, safe_top, _, safe_height]: [f64; 4],
        margin: f64,
    ) -> bool {
        let [_, top, _, height] = self.frame;
        let [start, end] = self.adjusted;
        let near = |a: f64, b: f64| (a - b).abs() <= 0.5;
        near(top, page_top)
            && near(height, page_height)
            && near(self.offset, -start)
            && near(top + start, safe_top + margin)
            && near(top + height - end, safe_top + safe_height - margin)
    }
}

#[test]
fn duo_scroll_rejects_missing_or_repeated_clearance() {
    let guide = [0., 82., 382., 562.];
    let page = [0., 0., 466., 678.];
    let mut port = ContentScroll {
        frame: page,
        adjusted: [102., 54.],
        offset: -102.,
        mode: 2,
        automatic: true,
        vertical: [0.; 2],
    };
    assert!(port.follows_guide(page, guide, 20.));
    port.offset = -82.;
    assert!(!port.follows_guide(page, guide, 20.));
    for adjusted in [[82., 54.], [102., 34.], [184., 54.], [102., 88.]] {
        port.adjusted = adjusted;
        port.offset = -adjusted[0];
        assert!(!port.follows_guide(page, guide, 20.), "{adjusted:?}");
    }
}
