use exact_apple_tool::{
    build::{build_app_from, Options, Product},
    root, run,
    simulator::Simulator,
    strings,
};
use exact_session_host::{Answered, Host, Record};
use exact_session_ios::Ios;
use serde_json::Value;

mod wake;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[allow(dead_code)]
#[path = "../../../../session/ios/src"]
mod leased {
    mod pool;

    pub(super) fn read_release(
        product: &super::Product,
        source: &super::Path,
    ) -> Result<super::Value, String> {
        let holder = exact_session_host::lease::Holder::current("canvas-accent", source)?;
        let mut device = pool::Device::lease(holder, &product.identifier, false, |_| Ok(()))?;
        device.install(product)?;
        let witness = device.documents(product)?.join("canvas-resident.json");
        let pid = device.start(product, &[])?;
        let answer = super::read_witness(&witness);
        device.stop(pid)?;
        device.delete()?;
        answer
    }
}

#[test]
#[ignore = "launches a resident app on a pooled simulator and reads presented canvas pixels"]
fn resident_canvas_presents_only_accepted_drawings() -> Result<(), String> {
    let out = output();
    let staged = stage(&out, "app", serde_json::json!({}))?;
    let (_host, witness) = resident(&staged, &out, "canvas")?;
    check_pixels(&read_witness(&witness)?)
}

#[test]
#[ignore = "opens an app with app calls and a Canvas drawer on a pooled simulator"]
fn resident_call_answer_paints_canvas() -> Result<(), String> {
    let out = output();
    let staged = stage(&out, "call-app", serde_json::json!({"callColour": true}))?;
    fs::write(
        staged.join("app.contract"),
        include_str!("call-answer.contract"),
    )
    .map_err(|error| error.to_string())?;
    let (mut host, witness) = resident(&staged, &out, "call-canvas")?;
    let text = |host: &mut Ios| host.send(Record::Texts("answer".into())).result;
    let shown = text(&mut host);
    if !matches!(shown, Ok(Answered::Texts(ref texts)) if texts == &["#d02020"]) {
        return Err(format!("call answer did not reach UIKit: {shown:?}"));
    }
    let before = read_witness(&witness)?;
    check_call_colour(&before)?;
    eprintln!("app answer #d02020: {before}");
    let pressed = host.send(Record::Press("wrong-colour".into()));
    assert!(
        matches!(
            pressed.result,
            Ok(Answered::Input {
                verdict: exact_session_host::Verdict::Accepted,
                ..
            })
        ),
        "{pressed:?}"
    );
    let seeded = wait_for_witness(&witness, |row| row["width"] == 62)?;
    assert_eq!(seeded["fill"], serde_json::json!([32, 80, 208]), "{seeded}");
    assert!(matches!(text(&mut host), Ok(Answered::Texts(texts)) if texts == ["#d02020"]));
    let refusal = check_call_colour(&seeded).unwrap_err();
    assert!(
        refusal.starts_with("the call answer did not paint its colour"),
        "{refusal}"
    );
    eprintln!("substituted drawer input refused: {refusal}");
    Ok(())
}

fn check_call_colour(row: &Value) -> Result<(), String> {
    if row["fill"] != serde_json::json!([208, 32, 32])
        || row["paintedPixels"].as_u64().unwrap_or(0) == 0
    {
        return Err(format!("the call answer did not paint its colour: {row}"));
    }
    Ok(())
}

#[test]
#[ignore = "opens a resident GPU fallback with a registered Canvas drawer on a pooled simulator"]
fn resident_gpu_surface_presents_its_children() -> Result<(), String> {
    let out = output();
    let staged = stage(&out, "gpu-app", serde_json::json!({"undrawn": true}))?;
    fs::write(
        staged.join("app.contract"),
        include_str!("undrawn.contract"),
    )
    .map_err(|error| error.to_string())?;
    let release = build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "gpu-canvas-release",
        &staged.join("app.contract"),
    )
    .expect_err("standalone release still needs a renderer for every surface");
    assert!(
        release.to_string().contains("Canvas surfaces [\"shader\"]"),
        "{release}"
    );
    let (mut host, witness) = resident(&staged, &out, "gpu-canvas")?;
    let text = host.send(Record::Texts("surface-child".into())).result;
    assert!(matches!(text, Ok(Answered::Texts(texts)) if texts == ["Child inside surface"]));
    let row = read_witness(&witness)?;
    check_call_colour(&row)?;
    check_gpu(&row["surface"])?;
    let paint = check_gpu(&row["paintSeed"]).unwrap_err();
    assert!(paint.starts_with("GPU surface painted"), "{paint}");
    let layout = check_gpu(&row["layoutSeed"]).unwrap_err();
    assert!(layout.starts_with("GPU surface child box"), "{layout}");
    eprintln!(
        "children-only surface: {}; seeds refused: {paint}; {layout}",
        row["surface"]
    );
    Ok(())
}

fn check_gpu(row: &Value) -> Result<(), String> {
    if row["alpha"] != 0 || row["drawingLeaves"] != 0 {
        return Err(format!(
            "GPU surface painted or mounted a drawing leaf: {row}"
        ));
    }
    if row["box"] != serde_json::json!([220, 90])
        || row["child"] != serde_json::json!([8, 6, 170, 24])
    {
        return Err(format!("GPU surface child box differs from layout: {row}"));
    }
    Ok(())
}

fn output() -> PathBuf {
    root().join(format!(
        "target/resident-canvas/products/{}",
        std::process::id()
    ))
}

fn stage(out: &Path, app: &str, witness: Value) -> Result<PathBuf, String> {
    let staged = out.join(app);
    exact_session::copy_app(&root().join("apple/tool/tests/canvas/resident"), &staged)
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(staged.join("assets")).map_err(|error| error.to_string())?;
    fs::write(
        staged.join("assets/canvas-witness.json"),
        witness.to_string(),
    )
    .map_err(|error| error.to_string())?;
    Ok(staged)
}

fn resident(staged: &Path, out: &Path, name: &str) -> Result<(Ios, PathBuf), String> {
    let (mut host, path) = launch(staged, out, name)?;
    let opened = host
        .send(Record::Open("/".into()))
        .result
        .map_err(|error| error.message)?;
    if !matches!(opened, Answered::Opened(Ok(ref url)) if url == "/") {
        return Err(format!(
            "UIKit did not present the opened canvas: {opened:?}"
        ));
    }
    Ok((host, path))
}

fn launch(staged: &Path, out: &Path, name: &str) -> Result<(Ios, PathBuf), String> {
    let host = Ios::launch(name, staged, out)?;
    let device = host
        .device_id()
        .ok_or("resident is missing its simulator lease")?;
    let product =
        fs::read(out.join(name).join("product.json")).map_err(|error| error.to_string())?;
    let product: Product = serde_json::from_slice(&product).map_err(|error| error.to_string())?;
    let data = run(
        "xcrun",
        &strings(&[
            "simctl",
            "get_app_container",
            device,
            &product.identifier,
            "data",
        ]),
    )
    .map_err(|error| error.to_string())?;
    Ok((
        host,
        Path::new(&data).join("Documents/canvas-resident.json"),
    ))
}

fn read_witness(path: &Path) -> Result<Value, String> {
    wait_for_witness(path, |_| true)
}

fn wait_for_witness(path: &Path, ready: impl Fn(&Value) -> bool) -> Result<Value, String> {
    let start = Instant::now();
    loop {
        match fs::read(path) {
            Ok(bytes) => {
                let row = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
                if ready(&row) {
                    return Ok(row);
                }
                if start.elapsed() >= Duration::from_secs(25) {
                    return Err(format!("the canvas witness did not settle: {row}"));
                }
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && start.elapsed() < Duration::from_secs(25) => {}
            Err(error) => {
                return Err(format!(
                    "the presented canvas witness did not write: {error}"
                ));
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "builds and launches the release Canvas 2D product on a simulator"]
fn release_canvas_presents_only_accepted_drawings() -> Result<(), String> {
    let staged = stage(&output(), "release-app", serde_json::json!({}))?;
    check_pixels(&release(&staged, "canvas-witness")?)?;
    wake::a_retired_canvas_wake_cannot_fire_the_replacement_timer()?;
    canvas_hidden_projection_is_recorded_for_the_plan_that_uses_it()
}

fn release(staged: &Path, name: &str) -> Result<Value, String> {
    release_checked(staged, name, |_| Ok(()))
}

fn release_checked(
    staged: &Path,
    name: &str,
    check_link: impl FnOnce(&Product) -> Result<(), String>,
) -> Result<Value, String> {
    let product = build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        name,
        &staged.join("app.contract"),
    )
    .map_err(|error| error.to_string())?;
    check_link(&product)?;
    let mut device = Simulator::named(&format!("canvas-release-{}", std::process::id()))
        .map_err(|error| error.to_string())?;
    let result = (|| {
        device
            .install(&product)
            .map_err(|error| error.to_string())?;
        let pid = device
            .start(&product, &[])
            .map_err(|error| error.to_string())?;
        device
            .tree(&product, "canvas-resident.json", pid)
            .map_err(|error| error.to_string())
    })();
    let deleted = device.delete().map_err(|error| error.to_string());
    let row = result?;
    deleted?;
    Ok(row)
}

fn check_pixels(row: &Value) -> Result<(), String> {
    eprintln!("{row}");
    let mut failures = Vec::new();
    if let Some(error) = row["error"]["message"].as_str() {
        failures.push(error.to_owned());
    }
    for (phase, color, width) in [
        ("mount", [208, 32, 32], 36),
        ("refused", [208, 32, 32], 36),
        ("press", [32, 80, 208], 62),
        ("rotation", [32, 80, 208], 62),
        ("dark", [32, 176, 96], 62),
    ] {
        let actual = &row[phase];
        if actual["fill"] != serde_json::json!(color)
            || actual["width"] != width
            || actual["outsideAlpha"] != 0
        {
            failures.push(format!("{phase}: wrong rectangle pixels: {actual}"));
        }
    }
    if row["press"]["boxWidth"]
        .as_u64()
        .zip(row["rotation"]["boxWidth"].as_u64())
        .is_none_or(|(before, after)| before == after)
    {
        failures.push("rotation did not change the canvas box".into());
    }
    if !row["refused"]["reason"]
        .as_str()
        .is_some_and(|reason| reason.contains("does not follow the held"))
    {
        failures.push(format!(
            "wrong-base seed did not reach scene refusal: {}",
            row["refused"]
        ));
    }
    if row["broken"]["paintedPixels"] != 0
        || row["broken"]["failure"] != "broken: fixture drawer refused"
    {
        failures.push(format!(
            "broken canvas did not settle blank with its named failure: {}",
            row["broken"]
        ));
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

#[test]
#[ignore = "presents twenty live drawers in development and release on iOS simulators"]
fn twenty_live_canvas_views_draw_past_the_worker_queue() -> Result<(), String> {
    let out = output();
    let staged = stage(&out, "tiles", serde_json::json!({"tiles": 20}))?;
    let contract = |seed| -> Result<(), String> {
        let mut source = String::from("component Tiles\n  view\n    column gap=2\n");
        for index in 0..20 {
            let fill = if seed && index == 19 { 0 } else { 5 };
            source += &format!(
                r##"      canvas surface=rectangle({fill},"#14954a") width=20 height=16 testId="tile-{index}""##,
            );
            source.push('\n');
        }
        fs::write(staged.join("app.contract"), source).map_err(|error| error.to_string())
    };
    contract(false)?;
    let (host, path) = resident(&staged, &out, "canvas-tiles")?;
    check_tiles(&read_witness(&path)?)?;
    drop(host);
    check_tiles(&release(&staged, "canvas-tiles")?)?;

    contract(true)?;
    let (_seed, path) = resident(&staged, &out, "canvas-tiles-seed")?;
    let refusal = check_tiles(&read_witness(&path)?).unwrap_err();
    eprintln!("seed refused: {refusal}");
    assert!(refusal.starts_with("19/20 painted tiles"), "{refusal}");
    Ok(())
}

fn check_tiles(row: &Value) -> Result<(), String> {
    let tiles = row["tiles"]
        .as_array()
        .ok_or("the tile witness did not settle")?;
    let painted = tiles
        .iter()
        .filter(|tile| {
            tile["fill"] == serde_json::json!([20, 149, 74])
                && tile["width"] == 5
                && tile["outsideAlpha"] == 0
                && tile["paintedPixels"].as_u64().is_some_and(|n| n > 0)
        })
        .count();
    let count = format!("{painted}/20 painted tiles");
    if painted != 20 || tiles.len() != 20 {
        return Err(format!("{count}: {tiles:?}"));
    }
    eprintln!("{count}");
    Ok(())
}

#[test]
#[ignore = "counts Canvas work on both sides of the resident simulator listener"]
fn one_canvas_changes_with_constant_listener_and_replay_work() -> Result<(), String> {
    let out = output();
    let staged = stage(&out, "cost", serde_json::json!({"measure": 2}))?;
    let mut failures = Vec::new();
    for (count, retained, seed) in [
        (2, 0, false),
        (16, 0, false),
        (16, 200, false),
        (16, 200, true),
    ] {
        work_fixture(&staged, count, retained, seed)?;
        let leg = if seed { "seed" } else { "control" };
        let name = format!("canvas-cost-{count}-{retained}-{leg}");
        let (mut host, path) = resident(&staged, &out, &name)?;
        await_witness(&path, "mount")?;
        let start = Instant::now();
        pressed(&mut host, "change")?;
        let changed = await_witness(&path, "press")?;
        let change_ms = start.elapsed().as_secs_f64() * 1000.;
        let start = Instant::now();
        pressed(&mut host, "quiet")?;
        let quiet = await_witness(&path, "quiet")?;
        let quiet_ms = start.elapsed().as_secs_f64() * 1000.;
        fs::write(
            out.join(format!("{name}-work.json")),
            serde_json::json!({
                "pressMilliseconds": change_ms, "quietMilliseconds": quiet_ms,
                "changed": changed, "settled": quiet,
            })
            .to_string(),
        )
        .map_err(|error| error.to_string())?;
        let result = check_work(&changed, &quiet);
        eprintln!(
            "canvases={count} unrelated={retained} seed={seed} press={change_ms:.3}ms quiet={quiet_ms:.3}ms {quiet}"
        );
        if seed {
            let refusal = result.unwrap_err();
            eprintln!("excess work refused: {refusal}");
            assert!(
                refusal.contains("the press visited another canvas"),
                "{refusal}"
            );
            assert_eq!(changed["press"]["sideCopies"], 0, "{refusal}");
        } else if let Err(error) = result {
            failures.push(format!(
                "{count} canvases with {retained} unrelated nodes: {error}"
            ));
        }
        let roots = quiet["quiet"]["rootVisits"]
            .as_u64()
            .ok_or("missing root visits")?;
        if roots > 0 {
            eprintln!("awaited text delta: {roots} retained root candidates; expected 0");
        }
    }
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    for (count, retained) in [(2, 0), (16, 200)] {
        work_fixture(&staged, count, retained, false)?;
        let row = release(&staged, &format!("canvas-cost-{count}-{retained}"))?;
        check_work_pixels(&row)?;
    }
    Ok(())
}

fn work_fixture(staged: &Path, count: usize, retained: usize, seed: bool) -> Result<(), String> {
    let mut source = r#"component Work
  state wide = false
  state quiet = false
  action change
    wide = true
  action settle
    quiet = true
  view
    column gap=2
      button press=change testId="change"
        text "Change"
      button press=settle testId="quiet"
        text "Quiet"
      text (quiet ? "Settled" : "Waiting") width=80 height=18 testId="sentinel"
"#
    .to_owned();
    source += r##"      canvas surface=rectangle(wide ? 8 : 5, wide ? "#d02020" : "#14954a") width=20 height=16 testId="tile-0""##;
    source.push('\n');
    for index in 1..count {
        source += &format!(
            r##"      canvas surface=rectangle(5,"#14954a") width=20 height=16 testId="tile-{index}""##,
        );
        source.push('\n');
    }
    for _ in 0..retained {
        source.push_str("      text \"Retained\" position=\"absolute\" top=600 width=8 height=8\n");
    }
    fs::write(staged.join("app.contract"), source).map_err(|error| error.to_string())?;
    fs::write(
        staged.join("assets/canvas-witness.json"),
        serde_json::json!({"measure": count, "scan": seed}).to_string(),
    )
    .map_err(|error| error.to_string())
}

fn pressed(host: &mut Ios, target: &str) -> Result<(), String> {
    let answer = host
        .send(Record::Press(target.into()))
        .result
        .map_err(|error| error.message)?;
    if matches!(
        answer,
        Answered::Input {
            verdict: exact_session_host::Verdict::Accepted,
            through: exact_session_host::Through::Platform
        }
    ) {
        Ok(())
    } else {
        Err(format!("UIKit press {target}: {answer:?}"))
    }
}

fn await_witness(path: &Path, phase: &str) -> Result<Value, String> {
    let start = Instant::now();
    loop {
        if let Ok(bytes) = fs::read(path) {
            let row: Value = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
            if row.get(phase).is_some() {
                return Ok(row);
            }
        }
        if start.elapsed() >= Duration::from_secs(25) {
            return Err(format!("the Canvas work witness did not reach {phase}"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn check_work(changed: &Value, quiet: &Value) -> Result<(), String> {
    check_work_pixels(quiet)?;
    let press = &changed["press"];
    let mut excess = Vec::new();
    if press["visits"] != 1 {
        excess.push("the press visited another canvas".to_owned());
    }
    if press["sideCopies"] != 0 || quiet["quiet"]["sideCopies"] != 0 {
        excess.push(format!(
            "drawing-only publication copied {} retained side rows",
            press["sideCopies"]
        ));
    }
    if !excess.is_empty() {
        return Err(excess.join("\n"));
    }
    for field in ["requests", "replies", "rows", "draws", "marks"] {
        if press[field] != 1 || quiet["quiet"][field] != 0 {
            return Err(format!("{field}: press {press}, quiet {}", quiet["quiet"]));
        }
    }
    if press["commands"] != 3
        || press["commandReads"] != 3
        || quiet["quiet"]["visits"] != 0
        || quiet["quiet"]["commands"] != 0
        || quiet["quiet"]["commandReads"] != 0
    {
        return Err(format!(
            "command work: press {press}, quiet {}",
            quiet["quiet"]
        ));
    }
    Ok(())
}

fn check_work_pixels(row: &Value) -> Result<(), String> {
    if row["mount"]["width"] != 5
        || row["press"]["width"] != 8
        || row["press"]["fill"] != serde_json::json!([208, 32, 32])
        || row["quiet"]["width"] != 8
        || row["retained"]["changed"] != 0
    {
        return Err(format!(
            "Canvas work witness changed the wrong pixels: {row}"
        ));
    }
    Ok(())
}

#[test]
#[ignore = "reports the first unimplemented command in two installed iOS products"]
fn a_registered_drawer_refuses_its_first_unimplemented_command_by_surface() -> Result<(), String> {
    let out = output();
    let staged = stage(&out, "unsupported", serde_json::json!({"failed": "bad"}))?;
    fs::write(
        staged.join("app.contract"),
        r#"component Unsupported
  view
    canvas surface=unsupported() width=32 height=24 testId="bad"
"#,
    )
    .map_err(|error| error.to_string())?;
    let check = |row: Value| -> Result<(), String> {
        eprintln!("{row}");
        let actual = &row["failed"];
        if actual["paintedPixels"] != 0 || actual["failure"] !=
            "unsupported: UIKit Canvas refuses Save: record only supported Canvas 2D commands"
        {
            return Err(format!("the first unsupported command did not settle blank by name: {actual}"));
        }
        Ok(())
    };
    let (host, path) = resident(&staged, &out, "canvas-unsupported")?;
    check(read_witness(&path)?)?;
    drop(host);
    check(release(&staged, "canvas-unsupported")?)
}

#[test]
#[ignore = "checks the platform bitmap limit in supported UIKit publications"]
fn resident_canvas_names_an_oversized_backing() -> Result<(), String> {
    let out = output();
    let staged = stage(&out, "limit", serde_json::json!({"limit": true}))?;
    fs::write(
        staged.join("app.contract"),
        r##"component Oversized
  view
    canvas surface=rectangle(5,"#14954a") width=33000 height=16 testId="oversized"
"##,
    )
    .map_err(|error| error.to_string())?;
    let check = |row: Value| {
        let row = &row["limit"];
        eprintln!("{row}");
        if row["paintedPixels"] != 0
            || !row["failure"]
                .as_str()
                .is_some_and(|error| error.contains("side limit"))
        {
            return Err(format!(
                "an oversized canvas must paint nothing and name its side limit: {row}"
            ));
        }
        Ok(())
    };
    let (host, path) = resident(&staged, &out, "canvas-limit")?;
    check(read_witness(&path)?)?;
    drop(host);
    check(release(&staged, "canvas-limit")?)
}

#[test]
#[ignore = "seeds failure to create a replacement backing in the resident UIKit product"]
fn resident_canvas_keeps_pixels_when_backing_allocation_fails() -> Result<(), String> {
    let out = output();
    let staged = stage(
        &out,
        "allocation",
        serde_json::json!({"allocation": "fail"}),
    )?;
    let check = |witness: Value| {
        let mut after = witness["allocation"].clone();
        eprintln!("{after}");
        let failure = after
            .as_object_mut()
            .and_then(|row| row.remove("failure"))
            .ok_or("failed allocation did not report a canvas failure")?;
        if after != witness["mount"]
            || !failure
                .as_str()
                .is_some_and(|message| message.contains("could not allocate the canvas backing"))
        {
            return Err(format!(
                "allocation failure did not preserve the mounted bitmap: {witness}"
            ));
        }
        Ok(())
    };
    let (host, path) = resident(&staged, &out, "canvas-allocation")?;
    check(read_witness(&path)?)?;
    drop(host);
    check(release(&staged, "canvas-allocation")?)?;
    let seeded = stage(
        &out,
        "allocation-seed",
        serde_json::json!({"allocation": "drop-previous"}),
    )?;
    let (_host, path) = resident(&seeded, &out, "canvas-allocation-seed")?;
    let refusal = check(read_witness(&path)?).unwrap_err();
    eprintln!("discarded bitmap seed refused: {refusal}");
    assert!(refusal.starts_with("allocation failure did not preserve the mounted bitmap"));
    Ok(())
}

#[test]
#[ignore = "reopens a presentable route in the same simulator session after UIKit refuses a whole frame"]
fn resident_canvas_reopens_after_a_whole_refusal() -> Result<(), String> {
    let out = output();
    let staged = stage(
        &out,
        "whole-refusal",
        serde_json::json!({"recoverWhole": true}),
    )?;
    let entry = staged.join("app.contract");
    // Mount the drawer on recovery. A draw reply on the refused route would
    // supply another input before the test opens /good.
    let source = r##"routes nav
  refused "/"
  good "/good"
component App
  view
    main
      column navigationKey=`${top(nav).id}`
        if top(nav).name == "refused"
          view role="feed" aria-label="Unavailable"
        else
          text "Recovered" testId="recovered"
          canvas surface=rectangle(5,"#14954a") width=20 height=16
"##;
    fs::write(&entry, source).map_err(|error| error.to_string())?;
    let (mut host, _) = launch(&staged, &out, "canvas-whole-refusal")?;
    let rejected = host.send(Record::Open("/".into()));
    match rejected.result {
        Err(error) if error.message.contains("does not present feed") => {
            eprintln!("{}", error.message)
        }
        other => {
            return Err(format!(
                "the first whole frame did not reach UIKit's feed refusal: {other:?}"
            ))
        }
    }
    assert_eq!(rejected.at.presented, 0);
    let recovered = host.send(Record::Open("/good".into()));
    if !matches!(recovered.result, Ok(Answered::Opened(Ok(ref url))) if url == "/good")
        || recovered.at.presented == 0
    {
        return Err(format!(
            "the next route did not present after a refused whole frame: {recovered:?}"
        ));
    }
    let texts = host.send(Record::Texts("recovered".into())).result;
    if !matches!(&texts, Ok(Answered::Texts(visible)) if visible == &["Recovered"]) {
        return Err(format!("the next route's text was not visible: {texts:?}"));
    }
    let check = |row: Value| {
        if row["recovered"]["text"] != "Recovered"
            || !row["refusal"]["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("does not present feed"))
        {
            return Err(format!(
                "the refused whole frame did not recover to the good route: {row}"
            ));
        }
        eprintln!("{row}");
        Ok(())
    };
    drop(host);
    // The release build rejects feed before linking. Supply the refused plan after
    // linking so the first whole frame still exercises the runtime refusal.
    let refused = contract::compile_path(&entry).map_err(|error| error.to_string())?;
    fs::write(&entry, source.replace(r#"role="feed""#, r#"role="group""#))
        .map_err(|error| error.to_string())?;
    check(release_checked(
        &staged,
        "canvas-whole-refusal",
        |product| {
            fs::write(product.bundle.join("hello.plan"), refused.encode())
                .map_err(|error| error.to_string())
        },
    )?)
}

#[test]
#[ignore = "UIKit supplies the Canvas backing scale from the attached view's display trait"]
fn resident_canvas_reads_its_mounted_display_scale() -> Result<(), String> {
    let out = output();
    let staged = stage(
        &out,
        "display-trait",
        serde_json::json!({"tiles": 1, "traitScale": 2}),
    )?;
    fs::write(
        staged.join("app.contract"),
        r##"component App
  view
    canvas surface=rectangle(5,"#14954a") width=20 height=16 testId="tile-0"
"##,
    )
    .map_err(|error| error.to_string())?;
    let check = |row: Value| {
        let tile = &row["tiles"][0];
        eprintln!("{tile}");
        if tile["scale"] != 2 || tile["width"] != 5 || tile["paintedPixels"] != 240 {
            return Err(format!(
                "the canvas did not draw with its mounted 2x display trait: {tile}"
            ));
        }
        Ok(())
    };
    let (host, path) = resident(&staged, &out, "canvas-display-trait")?;
    check(read_witness(&path)?)?;
    drop(host);
    check(release(&staged, "canvas-display-trait")?)
}

#[test]
#[ignore = "reads the accent from scoped Canvas currentColor in both UIKit publications"]
fn canvas_current_colour_reads_the_authored_accent() -> Result<(), String> {
    let out = output();
    let staged = stage(
        &out,
        "accent-app",
        serde_json::json!({"tiles": 5, "layout": true}),
    )?;
    let data = staged.join("data/src");
    fs::rename(data.join("lib.rs"), data.join("fixture.rs")).map_err(|error| error.to_string())?;
    fs::write(data.join("lib.rs"), include_str!("layout-drawer.rs"))
        .map_err(|error| error.to_string())?;
    fs::copy(
        root().join("apps/caltrain/data/src/map.rs"),
        data.join("map.rs"),
    )
    .map_err(|error| error.to_string())?;
    fs::write(
        staged.join("app.contract"),
        r##"routes nav
  home "/" render=build
  notfound

component App
  derive current = top(nav)
  state picked = false
  action pick
    picked = true
  view
    main navigationKey=`${current.id}` position="relative" viewport-fit="cover" width="100%" height="100%"
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}` navigationBar="none" position="absolute" inset=0
          scroll width="100%" height="100%" padding-top="env(safe-area-inset-top)" box-sizing="border-box"
            column
              row width=190 testId="header"
                text "Mountain View" font-size=24 font-weight=700
                column
                  button press=pick appearance="none" testId="control"
                    text "Web deck" font-size=13 font-weight=600
              row width=102 testId="row" border-radius=16 background-color="light-dark(#eeeeee, #212121)"
                text "08" font-size=28 font-weight=700
                text "to San Francisco" font-size=13 testId="detail"
              column accent-color="light-dark(#a92d21, #ff9b90)" color-scheme="light"
                canvas surface=rectangle(5,"currentColor") color="AccentColor" width=20 height=16 testId="tile-0"
              column accent-color="light-dark(#a92d21, #ff9b90)" color-scheme="dark"
                canvas surface=rectangle(5,"currentColor") color="AccentColor" width=20 height=16 testId="tile-1"
                canvas surface=rectangle(5,"currentColor") accent-color="auto" color="AccentColor" width=20 height=16 testId="tile-2"
              canvas surface=rectangle(5,"currentColor") color="AccentColor" color-scheme="dark" width=20 height=16 testId="tile-3"
              column accent-color="light-dark(#a92d21, #ff9b90)"
                canvas surface=rectangle(5,"currentColor") color="AccentColor" width=20 height=16 testId="tile-4"
              canvas surface=railMap() width=362 height=240 testId="line-map"
"##,
    )
    .map_err(|error| error.to_string())?;
    let (host, witness) = resident(&staged, &out, "canvas-accent")?;
    let development = read_witness(&witness)?;
    drop(host);
    let product = build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "canvas-accent",
        &staged.join("app.contract"),
    )
    .map_err(|error| error.to_string())?;
    let release = leased::read_release(&product, &staged)?;
    for (mode, observation) in [("development", development), ("release", release)] {
        for appearance in ["light", "dark"] {
            let row = &observation[appearance];
            let context = format!("{mode} {appearance}: {row}");
            let tiles = row["tiles"].as_array().expect("all five canvases mounted");
            assert_eq!(tiles.len(), 5, "{context}");
            assert_eq!(
                tiles[0]["fill"],
                serde_json::json!([169, 45, 33]),
                "{context}"
            );
            assert_eq!(
                tiles[1]["fill"],
                serde_json::json!([255, 155, 144]),
                "{context}"
            );
            assert_eq!(tiles[2]["fill"], tiles[3]["fill"], "{context}");
            assert_ne!(tiles[3]["fill"], tiles[1]["fill"], "{context}");
            assert_eq!(row["tints"][0], tiles[0]["fill"], "{context}");
            assert_eq!(row["tints"][1], tiles[1]["fill"], "{context}");
            assert_eq!(row["tints"][2], row["tints"][3], "{context}");
            let selected = usize::from(appearance == "dark");
            assert_eq!(tiles[4]["fill"], tiles[selected]["fill"], "{context}");
            assert_eq!(row["tints"][4], tiles[4]["fill"], "{context}");
            assert_eq!(row["buttonFits"], true, "{context}");
            assert_eq!(row["breakMode"], 0, "{context}");
            assert_eq!(row["limit"], 0, "{context}");
            assert_eq!(row["departureFits"], true, "{context}");
            assert_eq!(row["lines"], 2, "{context}");
            assert_eq!(row["clip"], row["viewport"], "{context}");
            assert_eq!(row["children"], 2, "{context}");
            let map = &row["map"];
            let count = |key: &str| map[key].as_f64().expect("UIKit map bitmap");
            let scale = count("pixelWidth") / row["mapWidth"].as_f64().expect("UIKit map width");
            let offset = count("trainColumn") - count("railColumn");
            assert!((offset + 18. * scale).abs() <= 1., "{context}");
            assert!(
                ((count("trainRow") + 0.5) / scale - 190.5).abs() <= 0.5,
                "{context}"
            );
            assert_eq!(
                row["corners"],
                serde_json::json!([true, true, true, true]),
                "{context}"
            );
            eprintln!("{context}");
        }
    }
    Ok(())
}

#[test]
#[ignore = "opens Image and Canvas together in resident and release UIKit products"]
fn image_and_canvas_share_the_acknowledged_revision() -> Result<(), String> {
    let out = output();
    let staged = stage(
        &out,
        "image-canvas-app",
        serde_json::json!({"imageCanvas": true}),
    )?;
    fs::copy(
        root().join("apps/caltrain/assets/caltrain.png"),
        staged.join("assets/picture.png"),
    )
    .map_err(|error| error.to_string())?;
    fs::write(staged.join("app.contract"), concat!(
        "component App\n  view\n    column\n",
        "      image \"assets/picture.png\" width=96 object-fit=\"contain\" testId=\"picture\"\n",
        "      canvas surface=rectangle(37,\"#d02020\") width=160 height=32 background-color=\"-exact-secondary-grouped-background\" testId=\"drawing\"\n",
    )).map_err(|error| error.to_string())?;
    let (host, witness) = resident(&staged, &out, "image-canvas")?;
    let development = read_witness(&witness)?;
    drop(host);
    assert_eq!(development["exercisedDeferredOpen"].as_bool(), Some(true));
    let published = release(&staged, "image-canvas-release")?;
    assert_eq!(
        development["imageDecodedOnMain"].as_bool(),
        Some(false),
        "{development}"
    );
    for row in [&development, &published] {
        check_call_colour(row)?;
        check_image_revision(row)?;
        assert_eq!(
            row["mapPaint"],
            serde_json::json!([0xffffffffu32, 0x1c1c1effu32]),
            "{row}"
        );
        let expected_ground = if row["dark"] == true { 28.0 } else { 255.0 };
        assert!(
            (row["mapGround"].as_f64().unwrap() - expected_ground).abs() < 2.0,
            "{row}"
        );
        let mut seed = row.clone();
        seed["imageRevision"] = serde_json::json!(row["revision"].as_u64().unwrap() + 1);
        assert!(check_image_revision(&seed)
            .unwrap_err()
            .contains("same revision"));
    }
    eprintln!("resident {development}; release {published}");
    Ok(())
}

fn check_image_revision(row: &Value) -> Result<(), String> {
    if row["firstImageRevision"].as_u64().unwrap_or(0) == 0
        || row["firstImagePaintedPixels"].as_u64().unwrap_or(0) == 0
    {
        return Err(format!(
            "the first acknowledged Image frame omitted its Canvas: {row}"
        ));
    }
    if row["imageRevision"] != row["revision"] {
        return Err(format!(
            "the image record and canvas did not share the same revision: {row}"
        ));
    }
    if row["revision"].as_u64().unwrap_or(0) == 0
        || row["imageHeight"].as_f64().unwrap_or(0.0) <= 0.0
        || row["imageLoaded"] != true
    {
        return Err(format!(
            "the revision did not present the decoded image with natural size: {row}"
        ));
    }
    Ok(())
}

#[test]
#[ignore = "records app-specific Canvas Swift invocations"]
fn canvas_hidden_projection_is_recorded_for_the_plan_that_uses_it() -> Result<(), String> {
    use exact_apple_tool::build::resident::Resident;

    let out = output();
    let drawing = "      canvas surface=rectangle(20,\"#14954a\") width=40 height=32\n";
    for (app, source, hidden, prompt) in [
        ("canvas-visible-row", format!("component App\n  view\n    row\n{drawing}"), false, false),
        ("canvas-hidden-row", format!("component App\n  state concealed = true\n  view\n    row aria-hidden=concealed\n{drawing}"), true, false),
        ("canvas-prompt-field", format!("{}{drawing}", include_str!("../accessibility/self-hidden-prompt.contract")), false, true),
    ] {
        let staged = stage(&out, app, serde_json::json!({}))?;
        fs::write(staged.join("app.contract"), source).map_err(|error| error.to_string())?;
        let product = Resident::launch(app, &out.join("publications").join(app), &staged)
            .map_err(|error| error.to_string())?;
        let swift =
            &product.build().publication.as_ref().unwrap().selection["swift flag selection"];
        eprintln!("{app}: {} executable bytes, {} Swift bytes; {swift}",
            product.executable_bytes, product.ledger["swift:ExactHello"]);
        for (flag, expected) in [("ACCESSIBILITY_HIDDEN", hidden), ("PROMPT_FIELDS", prompt)] {
            let check = |invocation: &str| {
                let args: Vec<_> = invocation.split_whitespace().collect();
                let copies = args.windows(2).filter(|pair| *pair == ["-D", flag]).count();
                if copies == usize::from(expected) {
                    Ok(())
                } else {
                    Err(format!("{app}: expected {flag} {expected}, recorded {copies} definitions"))
                }
            };
            check(swift)?;
            let pair = format!("-D {flag}");
            let seed = if expected {
                assert_eq!(swift.matches(&pair).count(), 1, "{swift}");
                swift.replacen(&pair, "", 1)
            } else {
                format!("{swift} {pair}")
            };
            eprintln!("Canvas build record seed refused: {}", check(&seed).unwrap_err());
        }
    }
    Ok(())
}

fn check_canvas_field_build(record: &exact_session_host::BuildRecord) -> Result<(), String> {
    let selection = &record
        .publication
        .as_ref()
        .ok_or("missing Canvas publication")?
        .selection;
    let check = |selection: &std::collections::BTreeMap<String, String>| {
        let rust = selection
            .get("rust flag selection")
            .map(String::as_str)
            .unwrap_or_default();
        let swift = selection
            .get("swift flag selection")
            .map(String::as_str)
            .unwrap_or_default();
        let features = selection
            .get("rust features")
            .map(String::as_str)
            .unwrap_or_default();
        let swift: Vec<_> = swift.split_whitespace().collect();
        if swift
            .windows(2)
            .any(|flags| flags == ["-D", "ACCESSIBILITY_HIDDEN"])
        {
            return Err("the Canvas fixture compiles hidden projection without a binding".into());
        }
        let missing = [
            (
                rust.split(',')
                    .any(|flag| flag.trim_end_matches(']') == "'exact_canvas_seek'"),
                "selected clock",
            ),
            (
                swift
                    .windows(2)
                    .any(|flags| flags == ["-D", "CANVAS_FIELD_EVENTS"]),
                "Swift field events",
            ),
            (
                features
                    .split_whitespace()
                    .any(|feature| feature == "canvas-draw"),
                "Rust drawing feature",
            ),
        ]
        .into_iter()
        .filter_map(|(present, label)| (!present).then_some(label))
        .collect::<Vec<_>>();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "the Canvas publication omits {}",
                missing.join(", ")
            ))
        }
    };
    check(selection)?;
    let key = "swift flag selection";
    let mut seed = selection.clone();
    seed.insert(key.into(), format!("{} -D ACCESSIBILITY_HIDDEN", seed[key]));
    let refusal = check(&seed).expect_err("the unused hidden projection seed escaped");
    assert_eq!(
        refusal,
        "the Canvas fixture compiles hidden projection without a binding"
    );
    eprintln!("Canvas build record seed refused: {refusal}");
    for (key, flag, label) in [
        (
            "rust flag selection",
            ",'--cfg','exact_canvas_seek'",
            "selected clock",
        ),
        (
            "swift flag selection",
            "-D CANVAS_FIELD_EVENTS",
            "Swift field events",
        ),
        ("rust features", "canvas-draw", "Rust drawing feature"),
    ] {
        let mut seed = selection.clone();
        assert_eq!(seed[key].matches(flag).count(), 1);
        seed.insert(key.into(), seed[key].replacen(flag, "", 1));
        let refusal = check(&seed).expect_err("the incomplete build record seed escaped");
        assert_eq!(refusal, format!("the Canvas publication omits {label}"));
        eprintln!("Canvas build record seed refused: {refusal}");
    }
    Ok(())
}

#[test]
#[ignore = "changes the UIKit field's first responder in resident and release Canvas hosts"]
fn canvas_field_delivers_focus_and_blur() -> Result<(), String> {
    let out = output();
    let staged = stage(
        &out,
        "field-focus-app",
        serde_json::json!({"fieldFocus": true}),
    )?;
    fs::write(
        staged.join("app.contract"),
        r##"component App
  state status = "cold"
  state entered = "ready"
  action focusing
    status = "focused"
  action blurring
    status = "blurred"
  action pressing
    entered = "pressed"
  action editing(value: string)
    entered = value
  action settle
    entered = "settled"
  task deadline when entered == "Palo"
    after(250, settle)
  view
    column
      input focus=focusing blur=blurring input=editing aria-label="Station" width=100 height=40 testId="field"
      button "Press" press=pressing testId="field-press"
      text entered testId="input-status"
      text status testId="status"
      canvas surface=rectangle(36,"#d02020") width=160 height=32 testId="drawing"
"##,
    )
    .map_err(|error| error.to_string())?;
    let published = release_checked(&staged, "canvas-field-focus-release", |product| {
        let bytes =
            fs::read(product.bundle.with_file_name("link.map")).map_err(|e| e.to_string())?;
        let map = String::from_utf8_lossy(&bytes);
        let (_, symbols) = map
            .split_once("# Symbols:\n")
            .ok_or("Canvas link map has no live symbols")?;
        check_canvas_field_entries(symbols)?;
        let seeded = format!("0x1000\t0x4\t[  3] _exact_session_native\n{symbols}");
        let refusal =
            check_canvas_field_entries(&seeded).expect_err("raw native link seed escaped");
        assert!(
            refusal.contains("links the raw exact_session_native entry"),
            "{refusal}"
        );
        eprintln!("Canvas link seed refused: {refusal}");
        Ok(())
    })?;
    let (mut host, witness) = resident(&staged, &out, "field-focus")?;
    let Ok(Answered::Build(record)) = host.send(Record::Build).result else {
        return Err("the resident Canvas product did not report its build selection".into());
    };
    check_canvas_field_build(&record)?;
    let mut development = read_witness(&witness)?;
    drop(host);
    let expected = serde_json::json!({
        "focus": {"text": "focused", "firstResponder": true},
        "blur": {"text": "blurred", "firstResponder": false},
        "stale": {"text": "blurred", "firstResponder": false, "turns": 0, "publications": 0},
        "press": {"text": "pressed"},
        "edit": {"text": "Palo"},
    });
    let seed = development.as_object_mut().unwrap().remove("seed").unwrap();
    let check = |phase, reading: &Value| {
        if reading == &expected[phase] {
            Ok(())
        } else {
            Err(format!(
                "{phase}: expected a settled field action, got {reading}"
            ))
        }
    };
    for phase in ["focus", "blur", "stale", "press", "edit"] {
        check(phase, &development[phase])?;
    }
    assert_eq!(
        seed,
        serde_json::json!({"text": "blurred", "firstResponder": true})
    );
    eprintln!("field seed refused: {}", check("focus", &seed).unwrap_err());
    for phase in ["focus", "blur", "stale", "press", "edit"] {
        check(phase, &published[phase])?;
    }
    canvas_field_reverted_before_blur_is_quiet()?;
    canvas_unfocused_change_only_field_commits_once()?;
    assert_eq!(
        published["deadline"],
        serde_json::json!({"text": "settled"})
    );
    Ok(())
}

#[test]
#[ignore = "types and presses on both standalone Canvas publications"]
fn canvas_key_product_keeps_its_editor_and_button() -> Result<(), String> {
    let out = output();
    let staged = stage(
        &out,
        "field-input-app",
        serde_json::json!({"fieldInput": true}),
    )?;
    fs::write(
        staged.join("app.contract"),
        r##"component App
  state value = "A"
  state taps = 0
  action edit(text: string)
    value = text
  action key(name: string)
    taps = taps + 10
  action tap
    taps = taps + 1
  view
    column
      input value=value input=edit keydown=key aria-label="Editor" width=180 height=40 testId="field"
      button "Tap" press=tap width=180 height=44 testId="tap"
      text `${value}:${taps}` testId="status"
      canvas surface=rectangle(36,"#d02020") width=160 height=32 testId="drawing"
"##,
    )
    .map_err(|error| error.to_string())?;
    let mut products = Vec::new();
    for development in [false, true] {
        products.push(
            build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "canvas-field-input",
                &staged.join("app.contract"),
            )
            .map_err(|error| error.to_string())?,
        );
    }
    let mut device =
        Simulator::named_for_automation(&format!("canvas-field-input-{}", std::process::id()))
            .map_err(|error| error.to_string())?;
    let result = (|| -> Result<(), String> {
        for product in products {
            device
                .install(&product)
                .map_err(|error| error.to_string())?;
            let pid = device
                .start(&product, &[])
                .map_err(|error| error.to_string())?;
            let read = device.tree(&product, "canvas-resident.json", pid);
            device.stop(pid).map_err(|error| error.to_string())?;
            let row = read.map_err(|error| error.to_string())?;
            assert_eq!(
                row["edit"],
                serde_json::json!({"text": "AB:0", "turns": 1}),
                "{row}"
            );
            assert_eq!(
                row["press"],
                serde_json::json!({"text": "AB:1", "turns": 1}),
                "{row}"
            );
        }
        Ok(())
    })();
    let deleted = device.delete().map_err(|error| error.to_string());
    result?;
    deleted
}

fn field_change_fixture(out: &Path, options: Value, readers: bool) -> Result<PathBuf, String> {
    let staged = stage(out, "change-field-app", options)?;
    let mut source = r##"component App
  state value = "A"
  state changes = 0
  action change(text: string)
    value = text
    changes = changes + 1
  action key(name: string)
    changes = changes + 10
  action hover(entered: bool)
    changes = changes + 100
  view
    column
      input value=value change=change aria-label="Editor" width=180 height=40 testId="field"
      text `${value}:${changes}` testId="status"
      canvas surface=rectangle(36,"#d02020") width=160 height=32 testId="drawing"
"##
    .to_owned();
    if readers {
        source.push_str(
            "      input keydown=key aria-label=\"Key\"\n      text \"Hover\" hover=hover\n",
        );
    }
    fs::write(staged.join("app.contract"), source).map_err(|error| error.to_string())?;
    Ok(staged)
}

fn canvas_field_reverted_before_blur_is_quiet() -> Result<(), String> {
    let out = output();
    let staged = field_change_fixture(&out, serde_json::json!({"fieldChange": true}), true)?;
    let check = |publication: &str, witness: Value| {
        for (step, editor) in [
            ("initial", "A"),
            ("typed", "B"),
            ("undone", "A"),
            ("blurred", "A"),
        ] {
            assert_eq!(
                witness[step],
                serde_json::json!({"editor": editor, "result": "A:0"}),
                "{publication}, {step}: {witness}"
            );
        }
        assert_eq!(witness.get("error"), None);
        eprintln!("{publication}: {witness}");
    };
    check("release", release(&staged, "canvas-field-change")?);
    let (_host, witness) = resident(&staged, &out, "field-change")?;
    let map = fs::read(out.join("field-change/link.map")).map_err(|e| e.to_string())?;
    let map = String::from_utf8_lossy(&map);
    let (_, symbols) = map
        .split_once("# Symbols:\n")
        .ok_or("Canvas link map has no live symbols")?;
    for name in [
        "_exact_canvas_install_key_receiver",
        "_exact_canvas_install_hover_receiver",
    ] {
        assert!(
            canvas_symbol_is_live(symbols, name),
            "{name} omitted from the resident plan"
        );
    }
    let row = read_witness(&witness)?;
    assert_eq!(
        row["seed"],
        serde_json::json!({"editor": "A", "result": "A:1"}),
        "{row}"
    );
    check("development", row);
    Ok(())
}

fn canvas_unfocused_change_only_field_commits_once() -> Result<(), String> {
    let out = output();
    let staged = field_change_fixture(&out, serde_json::json!({"unfocusedChange": true}), false)?;
    let check = |publication, row: Value| {
        assert_eq!(row.get("error"), None, "{publication}: {row}");
        assert_eq!(
            row["initial"],
            serde_json::json!({"editor": "A", "result": "A:0"})
        );
        assert_eq!(
            row["unfocused"],
            serde_json::json!({"editor": "B", "result": "B:1"}),
            "{publication}: {row}"
        );
        eprintln!("{publication}: {row}");
    };
    check("release", release(&staged, "canvas-field-fill")?);
    let (_host, path) = resident(&staged, &out, "field-fill")?;
    let row = read_witness(&path)?;
    assert_eq!(
        row["seed"],
        serde_json::json!({"editor": "C", "result": "B:1"})
    );
    check("development", row);
    Ok(())
}

fn canvas_symbol_is_live(symbols: &str, symbol: &str) -> bool {
    symbols
        .lines()
        .take_while(|line| *line != "# Dead Stripped Symbols:")
        .any(|line| {
            line.rsplit_once("] ")
                .is_some_and(|(_, name)| name == symbol)
        })
}

fn check_canvas_field_entries(symbols: &str) -> Result<(), String> {
    let contains = |symbol| canvas_symbol_is_live(symbols, symbol);
    if contains("_exact_session_native") {
        return Err("captured Canvas links the raw exact_session_native entry".into());
    }
    if !contains("_exact_canvas_post_native") {
        return Err("captured Canvas needs the exact_canvas_post_native entry".into());
    }
    Ok(())
}

#[test]
#[ignore = "builds the real drawer roster and checks both resident and standalone admission"]
fn canvas_admission_names_both_argument_counts() -> Result<(), String> {
    use exact_apple_tool::build::resident::Resident;

    let staged = stage(&output(), "arity-app", serde_json::json!({}))?;
    let source = staged.join("app.contract");
    let author = |first: &str, second: &str| -> Result<(), String> {
        fs::write(&source, format!(
            "component App\n  view\n    column\n      canvas surface=rectangle({first}) width=160 height=32\n      canvas surface=rectangle({second}) width=160 height=32\n"
        )).map_err(|error| error.to_string())
    };
    // The actual worker declares two arguments for rectangle.
    let valid = r##"36,"#d02020""##;
    author(valid, valid)?;
    Resident::preflight("arity", &staged).map_err(|error| error.to_string())?;
    author("36", r##"36,"#d02020",0"##)?;
    let error = Resident::preflight("arity", &staged)
        .expect_err("the build accepted both bad drawer arities")
        .to_string();
    for (node, line, count) in [(1, 4, 1), (2, 5, 3)] {
        let expected = format!("app.contract:{line}:7: UIKit cannot present Canvas plan node {node} (surface `rectangle`). Bound argument count is {count}. The drawer declares 2.");
        assert!(error.contains(&expected), "{error}");
    }
    let release = build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "canvas-arity-release",
        &source,
    )
    .expect_err("release accepted both bad drawer arities");
    assert!(
        release.to_string().contains("Bound argument count is 1"),
        "{release}"
    );
    assert!(
        release.to_string().contains("Bound argument count is 3"),
        "{release}"
    );
    eprintln!("drawer arity seeds refused: {error}");
    Ok(())
}
