const PRESS_BEFORE_VIEWPORT: &str = "a queued image-host press survives a viewport sample";

#[test]
#[ignore = "reads the image host with a press queued ahead of an inset change"]
fn image_press_before_viewport_sample() -> Result<()> {
    build::prebuild(true)?;
    let dir = root().join("target/scene-admission/viewport-image-press");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("app.json"), include_str!("app.json")).map_err(|e| e.to_string())?;
    let source = dir.join("app.contract");
    fs::write(&source, include_str!("viewport_image_press.contract")).map_err(|e| e.to_string())?;
    let mut device = pool::Device::lease(
        Holder::current("viewport-image-press", &dir)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let mut findings = Vec::new();
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                reference: false,
                development,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        let documents = device.documents(&product)?;
        let name = "viewport-image-press-reading";
        let path = documents.join(name);
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        let pid = device.start(
            &product,
            &[
                "--tree",
                name,
                "--scene-admission",
                "--viewport-frames",
                "--press-before-viewport",
            ],
        )?;
        let reading = capture(&documents, name);
        device.stop(pid)?;
        let reading = reading?;
        let frames = reading["viewportFrames"].as_array().unwrap();
        assert!(
            frames.len() >= 2,
            "the sampled inset change must publish: {reading}"
        );
        let final_frame = frames.last().unwrap();
        if final_frame["padding"] != json!([0, 0, 0, 0]) {
            let old_top = frames[0]["padding"][0].as_f64().unwrap();
            assert_eq!(final_frame["padding"][0].as_f64(), Some(old_top + 100.0));
            findings.push(format!("development={development} the inset revision published but Show plain was dropped: {final_frame}"));
        }
    }
    device.delete()?;
    transition(PRESS_BEFORE_VIEWPORT, findings)
}

#[test]
#[ignore = "reads safe-area padding before and after rotation on a leased iPhone simulator"]
fn safe_area_padding_matches_uikit() -> Result<()> {
    build::prebuild(true)?;
    let dir = root().join("target/scene-admission/safe-area-fixture");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("app.json"), include_str!("app.json")).map_err(|e| e.to_string())?;
    let source = dir.join("app.contract");
    fs::write(&source, include_str!("safe_area.contract")).map_err(|e| e.to_string())?;
    let mut device = pool::Device::lease(
        Holder::current("safe-area", &dir)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let mut failures = vec![];
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                reference: false,
                development,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        set_appearance(&device, "light")?;
        let readings = read_rotation(&mut device, &product, "")?;
        failures.extend(check_scroll_geometry(&readings, development, "light"));
        if development {
            check_inset_work(&readings)?;
        }
        let [portrait, landscape, plain, ..] = readings;
        let first = &portrait["admission"];
        let rotated = &landscape["admission"];
        let frames = portrait["viewportFrames"].as_array().unwrap();
        if frames.len() != 1 || frames[0]["revision"] != 1 {
            failures.push(format!(
                "development={development} cold open published {frames:?}"
            ));
        }
        if let Some(frame) = frames.first() {
            if let Err(error) = check_padding(frame, true) {
                failures.push(format!(
                    "development={development} first cold frame: {error}"
                ));
            }
        }
        match check_rotation_frames(&portrait, &landscape) {
            Ok(count) => eprintln!("development={development}: {count} rotation revisions"),
            Err(error) => failures.push(format!("development={development}: {error}")),
        }
        if first["safeArea"][2].as_f64().unwrap_or(0.0) <= 0.0
            || first["safeArea"] == rotated["safeArea"]
            || !landscape["rotationError"].is_null()
        {
            return Err(format!("use a home-indicator device with portrait and landscape support: {first} / {landscape}").into());
        }
        for (orientation, row, padded) in [
            ("portrait", first, true),
            ("landscape", rotated, true),
            ("plain", &plain["admission"], false),
        ] {
            eprintln!("development={development} {orientation}: window {}; scroll {}; UIKit {}; padding {}; marker {}",
                row["window"], row["scroll"], row["safeArea"], row["padding"], row["marker"]);
            if let Err(error) = check_padding(row, padded) {
                failures.push(format!("development={development} {orientation}: {error}"));
            }
        }
        set_appearance(&device, "dark")?;
        let readings = read_rotation(&mut device, &product, "")?;
        failures.extend(check_scroll_geometry(&readings, development, "dark"));
        if development {
            check_inset_work(&readings)?;
            let readings = read_rotation(&mut device, &product, "scroll-inset-extra-write")?;
            let error =
                check_inset_work(&readings).expect_err("refuse two writes per new scroll view");
            assert!(error.contains("[2, 2, 4, 4, 4]"), "{error}");
            eprintln!("scroll-inset-extra-write refused: {error}");
            let [portrait, landscape, ..] =
                read_rotation(&mut device, &product, "safe-area-mixed-rotation")?;
            let frames = landscape["viewportFrames"].as_array().unwrap();
            let start = portrait["viewportFrames"].as_array().unwrap().len();
            let first = frames
                .get(start)
                .ok_or("mixed rotation did not publish a frame")?;
            assert_eq!(
                first["scroll"], first["window"],
                "the seed sends the new size"
            );
            assert_eq!(
                first["padding"], portrait["admission"]["safeArea"],
                "the seed sends the old insets"
            );
            let error = check_rotation_frames(&portrait, &landscape)
                .expect_err("refuse mixed rotation geometry");
            eprintln!("safe-area-mixed-rotation refused: {error}");
        }

        let fixture = include_str!("safe_area.contract");
        assert_eq!(fixture.matches("viewport-fit=\"cover\"").count(), 1);
        let routed = fixture.replacen(
            "viewport-fit=\"cover\"",
            "viewport-fit=(top(nav).name == \"covered\" ? \"cover\" : \"auto\")",
            1,
        );
        fs::write(
            &source,
            format!("routes nav\n  contained \"/\"\n  covered \"/covered\"\n{routed}"),
        )
        .map_err(|e| e.to_string())?;
        let product = build::build_app_from(
            Options {
                simulator: true,
                reference: false,
                development,
            },
            "scene-admission",
            &source,
        )?;
        fs::write(&source, fixture).map_err(|e| e.to_string())?;
        device.install(&product)?;
        for seed in ["", "viewport-stale-open"]
            .into_iter()
            .take(1 + usize::from(development))
        {
            let documents = device.documents(&product)?;
            for name in ["viewport-reopen", "viewport-reopen-contained"] {
                let path = documents.join(name);
                if path.exists() {
                    fs::remove_file(path).map_err(|e| e.to_string())?;
                }
            }
            let pid = device.start(
                &product,
                &[
                    "--tree",
                    "viewport-reopen",
                    "--scene-admission",
                    "--viewport-frames",
                    "--reopen-viewport",
                    "--applier-seed",
                    seed,
                ],
            )?;
            let contained = capture(&documents, "viewport-reopen-contained");
            let reopened = capture(&documents, "viewport-reopen");
            device.stop(pid)?;
            let (contained, reopened) = (contained?, reopened?);
            let before = contained["viewportFrames"].as_array().unwrap();
            let after = reopened["viewportFrames"].as_array().unwrap();
            assert_ne!(
                before.last().unwrap()["scroll"],
                before.last().unwrap()["window"]
            );
            let first = after.get(before.len()).ok_or("no reopened frame")?;
            match (seed, check_padding(first, true)) {
                ("", Ok(())) => {
                    eprintln!("development={development} first reopened frame: {first}")
                }
                ("viewport-stale-open", Err(error)) if first["padding"] == json!([0, 0, 0, 0]) => {
                    eprintln!("{seed} refused: {error}");
                }
                (_, result) => failures.push(format!(
                    "development={development} {seed} first reopened frame: {first}; {result:?}"
                )),
            }
        }
    }
    device.delete()?;
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn set_appearance(device: &pool::Device, appearance: &str) -> Result<()> {
    run(
        "xcrun",
        &strings(&["simctl", "ui", &device.id, "appearance", appearance]),
    )?;
    Ok(())
}

fn check_scroll_geometry(
    readings: &[Value; 5],
    development: bool,
    appearance: &str,
) -> Vec<String> {
    let mut failures = Vec::new();
    let phases = [
        ("portrait", 0),
        ("landscape", 0),
        ("plain", 0),
        ("restored", 0),
        ("scrolled", 48),
    ];
    for ((phase, offset), row) in phases.into_iter().zip(readings) {
        let geometry = &row["scrollGeometry"];
        eprintln!("development={development} {appearance} {phase} scroll geometry {geometry}");
        let top = |frame: &str| geometry["marker"][frame][1].as_f64();
        let expected_top = top("committed").map(|top| top - f64::from(offset));
        if geometry["checked"].as_u64().unwrap_or(0) == 0
            || row["dark"] != (appearance == "dark")
            || row["sideTravel"] != false
            || geometry["inset"] != geometry["adjustedInset"]
            || geometry["offset"] != json!([0, offset])
            || geometry["committed"] != geometry["presented"]
            || geometry["window"] != geometry["presented"]
            || top("presented") != expected_top
            || phase == "scrolled" && expected_top != Some(-48.)
            || !geometry["mismatch"].is_null()
            || !row["rotationError"].is_null()
        {
            failures.push(format!(
                "development={development} {appearance} {phase}: viewport cover must follow committed geometry and explicit scroll offset: {geometry}"
            ));
        }
    }
    failures
}

fn check_inset_work(readings: &[Value; 5]) -> std::result::Result<(), String> {
    let size = |index: usize| {
        readings[index]["scrollGeometry"]["checked"]
            .as_u64()
            .expect("presented nodes counted")
    };
    let (large, small) = (size(0), size(2));
    assert!(
        large >= 8 * small && small > 0,
        "{large} and {small} presented nodes"
    );
    // One assignment per constructed scroller. Rotations and scrolling retain it.
    let writes = readings
        .iter()
        .map(|row| row["insetWrites"].as_u64().unwrap())
        .collect::<Vec<_>>();
    let expected = [1, 1, 2, 2, 2];
    if writes == expected {
        eprintln!("scroll inset writes {writes:?}, large {large} nodes, small {small} nodes");
        Ok(())
    } else {
        Err(format!("scroll inset writes {writes:?}, expected {expected:?}; {large} and {small} presented nodes"))
    }
}

fn read_rotation(device: &mut pool::Device, product: &Product, seed: &str) -> Result<[Value; 5]> {
    let started = Instant::now();
    let documents = device.documents(product)?;
    let names = [
        "safe-area",
        "safe-area-landscape",
        "safe-area-plain",
        "safe-area-restored",
        "safe-area-scrolled",
    ];
    for name in names {
        let path = documents.join(name);
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    let pid = device.start(
        product,
        &[
            "--tree",
            names[0],
            "--scene-admission",
            "--rotate-admission",
            "--safe-area-check",
            "--viewport-frames",
            "--applier-seed",
            seed,
        ],
    )?;
    let readings = names.map(|name| capture(&documents, name));
    device.stop(pid)?;
    eprintln!(
        "viewport samples ({seed}): {:.1} ms elapsed",
        started.elapsed().as_secs_f64() * 1000.
    );
    let [portrait, landscape, plain, restored, scrolled] = readings;
    Ok([portrait?, landscape?, plain?, restored?, scrolled?])
}

fn check_rotation_frames(
    portrait: &Value,
    landscape: &Value,
) -> std::result::Result<usize, String> {
    let before = portrait["viewportFrames"].as_array().unwrap();
    let frames = landscape["viewportFrames"].as_array().unwrap();
    if !frames.starts_with(before) || frames.len() == before.len() {
        return Err(format!("rotation must append a publication: {frames:?}"));
    }
    for frame in &frames[before.len()..] {
        check_padding(frame, true)
            .map_err(|error| format!("rotation revision {}: {error}", frame["revision"]))?;
    }
    Ok(frames.len() - before.len())
}

#[test]
#[ignore = "presents the booted contained scene on a leased iPhone simulator"]
fn refused_cold_url_still_presents_the_booted_scene() -> Result<()> {
    build::prebuild(true)?;
    let dir = root().join("target/scene-admission/refused-viewport-fixture");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("app.json"), include_str!("app.json")).map_err(|e| e.to_string())?;
    let fixture = include_str!("safe_area.contract");
    assert_eq!(fixture.matches("viewport-fit=\"cover\"").count(), 1);
    let source = dir.join("app.contract");
    fs::write(
        &source,
        fixture.replacen("viewport-fit=\"cover\"", "viewport-fit=\"contain\"", 1),
    )
    .map_err(|e| e.to_string())?;
    let mut device = pool::Device::lease(
        Holder::current("refused-cold-url", &dir)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let mut failures = Vec::new();
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                reference: false,
                development,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        let documents = device.documents(&product)?;
        for (embed, seed) in [false, true].into_iter().flat_map(|embed| {
            ["", "skip-refused-cold-frame"]
                .into_iter()
                .take(1 + usize::from(development))
                .map(move |seed| (embed, seed))
        }) {
            let name = "refused-cold-url";
            let path = documents.join(name);
            if path.exists() {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
            let mut args = vec![
                "--tree",
                name,
                "--scene-admission",
                "--viewport-frames",
                "--url",
                "exact3:///missing",
                "--applier-seed",
                seed,
            ];
            if embed {
                args.push("--refused-embed");
            }
            let pid = device.start(&product, &args)?;
            let reading = capture(&documents, name);
            device.stop(pid)?;
            let reading = reading?;
            let session = &reading["sessions"][0];
            let frames = reading["viewportFrames"].as_array().unwrap();
            let booted = frames.len() == 1
                && frames[0]["revision"] == 1
                && frames[0]["padding"] == json!([0, 0, 0, 0])
                && frames[0]["scroll"][2] == reading["contentArea"][2]
                && frames[0]["scroll"][3] == reading["contentArea"][3];
            let diagnostic = session["refusal"].as_str().unwrap_or_default();
            if !diagnostic.contains("unknown location exact3:///missing")
                || !diagnostic.contains("open exact3:///")
            {
                failures.push(format!(
                    "development={development} embed={embed} {seed}: missing URL diagnostic: {session}"
                ));
            }
            if seed.is_empty() && !booted || !seed.is_empty() && !frames.is_empty() {
                failures.push(format!(
                    "development={development} embed={embed} {seed}: unexpected boot frames {frames:?}"
                ));
            } else {
                eprintln!(
                    "development={development} embed={embed} {seed}: {} boot frames; {diagnostic}",
                    frames.len()
                );
            }
        }
    }
    device.delete()?;
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

#[test]
#[ignore = "compares a partial view and a refused resident opening on a leased iPhone"]
fn viewport_witness_and_resident_refusal() -> Result<()> {
    build::prebuild(true)?;
    build::prebuild_resident()?;
    let dir = root().join("target/scene-admission/viewport-witness");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("app.json"), include_str!("app.json")).map_err(|e| e.to_string())?;
    let source = dir.join("app.contract");
    fs::write(&source, include_str!("safe_area.contract")).map_err(|e| e.to_string())?;
    let mut device = pool::Device::lease(
        Holder::current("viewport-witness", &dir)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let mut findings = vec![];
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                reference: false,
                development,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        let documents = device.documents(&product)?;
        let name = "partial-view";
        let path = documents.join(name);
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        let pid = device.start(&product, &["--tree", name, "--two", "--scene-admission"])?;
        let reading = capture(&documents, name);
        device.stop(pid)?;
        let reading = reading?;
        let row = &reading["admission"];
        assert_eq!(reading["sessions"].as_array().unwrap().len(), 2);
        assert!(row["scroll"][3].as_f64().unwrap() < row["window"][3].as_f64().unwrap());
        assert_eq!(
            row["padding"][2], 0,
            "the first view ends inside the window's safe area"
        );
        if row["safeArea"] != row["padding"] {
            findings.push(format!(
                "development={development} partial view reported the wrong insets: {row}"
            ));
        } else {
            eprintln!(
                "development={development} partial view inset sample: {}",
                row["safeArea"]
            );
        }
    }
    device.delete()?;
    let product = build::build_resident_from("viewport-witness", &dir.join("resident"), &source)?;
    let mut device = pool::Device::lease(
        Holder::current("viewport-refusal", &dir)?,
        &product.identifier,
        true,
        |_| Ok(()),
    )?;
    device.install(&product)?;
    let socket = format!("/tmp/exact-inset-refusal-{}.sock", std::process::id());
    let witness = dir.join("witness");
    let pid = device.start(
        &product,
        &[
            "--host-socket",
            &socket,
            "--host-witness",
            witness.to_str().ok_or("non-UTF-8 witness path")?,
            "--applier-seed",
            "safe-area-invalid",
        ],
    )?;
    let result = (|| -> Result<_> {
        let mut stream = connect_viewport_resident(&device, pid, &socket)?;
        let reply = viewport_resident_request(&mut stream, json!({"open":"/"}))?;
        let shown = viewport_resident_request(&mut stream, json!({"texts":""}))?;
        Ok((reply, shown))
    })();
    let stopped = device.stop(pid);
    if Path::new(&socket).exists() {
        fs::remove_file(socket).map_err(|e| e.to_string())?;
    }
    let (reply, shown) = result?;
    stopped?;
    if !reply["frameRefusal"]
        .as_str()
        .is_some_and(|s| s.contains("viewport update AppRefused"))
        || reply["editWork"]["open-publication-attempts"] != 0
        || shown["at"]["presented"] != 0
    {
        findings.push(format!("refused resident open should preserve its diagnostic and publish no frame: {reply} / {shown}"));
    } else {
        eprintln!("invalid opening sample refused: {reply}");
    }
    device.delete()?;
    if findings.is_empty() {
        Ok(())
    } else {
        Err(findings.join("\n").into())
    }
}

fn check_padding(row: &Value, padded: bool) -> std::result::Result<(), String> {
    let zeros = json!([0, 0, 0, 0]);
    let expected = if padded { &row["safeArea"] } else { &zeros };
    let points = |value: &Value| serde_json::from_value::<[f64; 4]>(value.clone());
    let [top, right, bottom, left] = points(expected).map_err(|e| e.to_string())?;
    let [x, y, width, height] = points(&row["window"]).map_err(|e| e.to_string())?;
    let marker = [
        x + left,
        y + top,
        width - left - right,
        height - top - bottom,
    ];
    if points(&row["padding"]).ok() != Some([top, right, bottom, left])
        || points(&row["marker"]).ok() != Some(marker)
        || row["scroll"] != row["window"]
    {
        return Err(format!(
            "wanted padding {expected} and marker {marker:?} in the full window: {row}"
        ));
    }
    Ok(())
}

#[test]
#[ignore = "counts viewport work in standalone and resident products on a leased iPhone"]
fn safe_area_viewport_work_is_bounded() -> Result<()> {
    build::prebuild(true)?;
    build::prebuild_resident()?;
    let dir = root().join("target/scene-admission/safe-area-count-fixture");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("app.json"), include_str!("app.json")).map_err(|e| e.to_string())?;
    let source = dir.join("app.contract");
    let mut device = pool::Device::lease(
        Holder::current("safe-area-work", &dir)?,
        "org.exact.skeleton.scene-admission.development",
        true,
        |_| Ok(()),
    )?;
    for readers in [2, 16] {
        let fixture = include_str!("safe_area.contract");
        assert_eq!(
            fixture.matches("range(1)").count(),
            1,
            "reader fixture anchor"
        );
        let fixture = fixture.replacen("range(1)", &format!("range({})", readers - 1), 1);
        fs::write(&source, fixture).map_err(|e| e.to_string())?;
        let standalone = build::build_app_from(
            Options {
                simulator: true,
                reference: false,
                development: true,
            },
            "scene-admission",
            &source,
        )?;
        let resident = build::build_resident_from(
            "safe-area-work",
            &dir.join(format!("resident-{readers}")),
            &source,
        )?;
        for (host, product, witness) in [
            ("standalone", &standalone, None),
            ("resident", &*resident, Some(dir.join("witness"))),
        ] {
            device.install(product)?;
            let rows = read_viewport_work(&mut device, product, witness.as_deref(), "")?;
            check_viewport_work(&rows, readers, host)?;
            if readers == 2 {
                for (seed, reason) in [
                    ("safe-area-duplicate", "rotation exceeded"),
                    ("safe-area-zero", "portrait geometry"),
                ] {
                    let rows = read_viewport_work(&mut device, product, witness.as_deref(), seed)?;
                    if seed == "safe-area-duplicate" {
                        let rotation = viewport_delta(&rows[1], &rows[2]);
                        // A seeded rotation can span two changed UIKit samples.
                        // The seed resends each accepted sample once, and the repeat is idle.
                        assert!(
                            matches!(rotation[..3], [2, 1, 1] | [4, 2, 2]),
                            "{host}: expected one duplicate per accepted rotation sample: {rotation:?}"
                        );
                        check_padding(&rows[2]["admission"], true)?;
                    } else {
                        assert_eq!(rows[0]["admission"]["padding"], json!([0, 0, 0, 0]));
                    }
                    match check_viewport_work(&rows, readers, host) {
                        Err(error) if error.to_string().contains(reason) => {
                            eprintln!("{host} {seed} refused: {error}")
                        }
                        result => panic!("{host} {seed} should fail with {reason}: {result:?}"),
                    }
                }
            }
        }
    }
    device.delete()?;
    Ok(())
}

fn check_viewport_work(rows: &[Value; 6], readers: u32, host: &str) -> Result<()> {
    let mut failures = Vec::new();
    for (i, name, count) in [
        (0, "portrait", readers),
        (1, "unchanged", readers),
        (2, "landscape", readers),
        (3, "plain", 0),
        (4, "inset-only", 0),
        (5, "repeated", 0),
    ] {
        let row = &rows[i];
        let padded = count != 0;
        let geometry = &row["admission"];
        if let Err(error) = check_padding(geometry, padded) {
            failures.push(format!("{name} geometry: {error}"));
        }
        if row["viewportWork"]["readers"] != count
            || !row["rotationError"].is_null()
            || row["refusal"] != ""
        {
            failures.push(format!(
                "{name}: expected {count} readers and a presented frame: {row}"
            ));
        }
    }
    let portrait = &rows[0]["admission"]["safeArea"];
    let landscape = &rows[2]["admission"]["safeArea"];
    if portrait[2].as_f64().unwrap_or(0.) <= 0. || portrait == landscape {
        failures.push(format!(
            "expected different portrait and landscape safe areas: {portrait}, {landscape}"
        ));
    }
    for (i, kind, bound) in [
        (1, "same reading sample", [0, 0, 0, 0]),
        (2, "rotation", [1, 1, 1, 2]),
        (4, "inset-only sample without readers", [1, 0, 0, 0]),
        (5, "same plain sample", [0, 0, 0, 0]),
    ] {
        let work = viewport_delta(&rows[i - 1], &rows[i]);
        eprintln!(
            "{host}, {readers} readers, {kind}, updates/layouts/revisions/takes {work:?}, {} ms",
            rows[i]["viewportWork"]["milliseconds"]
        );
        if work[..3] != bound[..3] || work[3] > bound[3] {
            failures.push(format!("{kind} exceeded {bound:?}, observed {work:?}"));
        }
    }
    let top = |i: usize| rows[i]["viewportWork"]["insetTop"].as_f64();
    if top(4).zip(top(3)).map(|(a, b)| a - b) != Some(11.0) {
        failures.push("the platform inset-only change must reach the listener".into());
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn read_viewport_work(
    device: &mut pool::Device,
    product: &Product,
    witness: Option<&Path>,
    seed: &str,
) -> Result<[Value; 6]> {
    let names = [
        "safe-area-work-portrait",
        "safe-area-work-unchanged",
        "safe-area-work-landscape",
        "safe-area-work-plain",
        "safe-area-work-inset",
        "safe-area-work-repeated",
    ];
    let documents = device.documents(product)?;
    let ready = documents.join("safe-area-work-ready");
    for name in names.into_iter().chain(["safe-area-work-ready"]) {
        let path = documents.join(name);
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    let socket = format!("/tmp/exact-safe-area-{}.sock", std::process::id());
    let mut args = vec![
        "--tree",
        "safe-area-work",
        "--safe-area-work",
        "--applier-seed",
        seed,
    ];
    if let Some(witness) = witness {
        args.extend([
            "--host-socket",
            &socket,
            "--host-witness",
            witness.to_str().ok_or("non-UTF-8 witness path")?,
        ]);
    }
    let pid = device.start(product, &args)?;
    let observed = (|| -> Result<[Value; 6]> {
        let _resident = if witness.is_some() {
            let mut connection = connect_viewport_resident(device, pid, &socket)?;
            let result = viewport_resident_request(&mut connection, json!({"open":"/"}))?;
            if result["result"]["Ok"]["opened"]["Ok"].is_null() {
                return Err(format!("resident safe-area fixture refused opening: {result}").into());
            }
            fs::write(&ready, []).map_err(|e| e.to_string())?;
            Some(connection)
        } else {
            None
        };
        let [a, b, c, d, e, f] = names.map(|name| capture(&documents, name));
        Ok([a?, b?, c?, d?, e?, f?])
    })();
    let stopped = device.stop(pid);
    if witness.is_some() && Path::new(&socket).exists() {
        fs::remove_file(socket).map_err(|e| e.to_string())?;
    }
    let rows = observed?;
    stopped?;
    Ok(rows)
}

fn connect_viewport_resident(
    device: &pool::Device,
    pid: i32,
    socket: &str,
) -> Result<std::os::unix::net::UnixStream> {
    use std::os::unix::net::UnixStream;

    let until = Instant::now() + Duration::from_secs(15);
    let stream = loop {
        match UnixStream::connect(socket) {
            Ok(stream) => break stream,
            Err(error) if Instant::now() >= until => return Err(error.to_string().into()),
            Err(_) => {
                device.live(pid)?;
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .map_err(|e| e.to_string())?;
    Ok(stream)
}

fn viewport_resident_request(
    stream: &mut std::os::unix::net::UnixStream,
    request: Value,
) -> Result<Value> {
    use std::io::{BufRead, BufReader, Write};

    writeln!(stream, "{request}").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| e.to_string().into())
}

fn viewport_delta(before: &Value, after: &Value) -> [u64; 4] {
    ["updates", "layouts", "revisions", "takes"].map(|field| {
        after["viewportWork"][field].as_u64().expect(field)
            - before["viewportWork"][field].as_u64().expect(field)
    })
}

#[test]
fn caltrain_home_scrollers_resolve_all_four_safe_area_paddings() {
    use exact_kernel_style::{Dimension, Env, NodeType, StyleId};
    use exact_plan::{BindingKind, Opcode, StrId};

    let plan = contract::compile_path(&root().join("apps/caltrain/app.contract")).unwrap();
    let env = Env::default().with_insets(62., 19., 34., 23.);
    let edges = [
        (StyleId::PaddingTop, 62.),
        (StyleId::PaddingRight, 19.),
        (StyleId::PaddingBottom, 34.),
        (StyleId::PaddingLeft, 23.),
    ];
    let mut scrollers = 0;
    for node in plan.nodes.iter() {
        if NodeType::from_wire(node.node_type) != Some(NodeType::ScrollView) {
            continue;
        }
        let rows = edges.map(|(edge, _)| {
            let binding = node
                .bindings
                .iter()
                .map(|id| plan.binding(id))
                .find(|binding| binding.kind == BindingKind::Style && binding.id == edge as u16)?;
            let code = binding.expr;
            let bytes = &plan.code[code.offset as usize..(code.offset + code.len) as usize];
            let [op, a, b, c, d, end] = *bytes else {
                return None;
            };
            if op != Opcode::Str as u8 || end != Opcode::Return as u8 {
                return None;
            }
            Dimension::parse_env(plan.str(StrId(u32::from_le_bytes([a, b, c, d]))))
        });
        let [Some(top), Some(right), Some(bottom), Some(left)] = rows else {
            continue;
        };
        let resolved = [top, right, bottom, left].map(|length| length.resolve(&env));
        assert_eq!(resolved, edges.map(|(_, points)| Dimension::Points(points)));
        scrollers += 1;
    }
    assert_eq!(scrollers, 2, "the two Home scroll presentations");
    eprintln!("Caltrain Home: {scrollers} scroll presentations each resolve four edges");
}
