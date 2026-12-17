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
    let steps =
        ["Toggle", "Toggle", "Detail", "Sheet", "Close", "Home"].map(|name| json!({"press":name}));
    let record = walk_with_capture(device, &product, "/", &steps, "", &[], |_, _, _, _, _| {
        Ok(None)
    })?;
    let states = record["walk"].as_array().unwrap();
    // UIKit raw values for darkContent and lightContent.
    let (dark, light) = (3, 1);
    let expected = [dark, light, dark, light, light, light, dark];
    assert_eq!(states.len(), expected.len());
    let toggle_frame = |index: usize| {
        states[index]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["text"] == "Toggle" && item["shown"] == true)
            .expect("visible toggle")["frame"]
            .clone()
    };
    let home = toggle_frame(0);
    assert!(home.is_array());
    assert_eq!(toggle_frame(2), home, "restoring the bars moved the toggle");
    assert_eq!(toggle_frame(6), home, "returning home moved the toggle");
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
