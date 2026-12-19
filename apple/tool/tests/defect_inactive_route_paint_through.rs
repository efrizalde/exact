//! Check the presented pixels of each stack and tab in release and development
//! (LLP 1207 D7). The seed bypasses controller placement in the development
//! build. Only the active route should paint when release gets the same flag.

use exact_apple_tool::{
    build::{self, Options, Product},
    root, run,
    simulator::{self, Simulator},
    strings, tool_command, Failure, Result,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufReader},
    path::{Path, PathBuf},
    thread::sleep,
    time::{Duration, Instant},
};

const SEED_NAME: &str = "ios-inactive-route-paint-through";
const MIN_MARKER_PIXELS: usize = 2_000;
const MIN_BEACON_PIXELS: usize = 5_000;
const MIN_BANNER_PIXELS: usize = 5_000;
const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);
const CONFIRM_DELAY: Duration = Duration::from_millis(120);

const PAINT_PROBE_APP: &str = r##"routes nav:
  tab home "/":
    detail "/detail"
  tab other "/other"
component App:
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  action pick(name: string):
    nav = select(nav, name)
  view:
    main display="flex" flex-direction="column" width="100%" height="100%" background-color="#f8fafc" navigationKey=`${top(nav).id}` navigationBack="back":
      for t in nav.tabs key=t.name:
        for e in t.stack key=e.id:
          column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0 padding=24 gap=16:
            column width="100%" min-height=44 background-color=(top(nav).name == "home" ? "#16a34a" : (top(nav).name == "detail" ? "#9333ea" : "#d97706")) testId="active-route-marker":
              text `Route: ${top(nav).name}` color="#ffffff"
            if e.name == "home":
              text "Home Active" font-size=22 testId="home-heading"
              button press=openDetail width="100%" min-height=52 background-color="#334155" testId="open-detail":
                text "Open Detail" color="#ffffff"
              button press=pick("other") width="100%" min-height=52 background-color="#334155" testId="switch-other":
                text "Switch Other" color="#ffffff"
              column width="100%" height=340 background-color="#dc2626" padding=24 testId="home-beacon":
                text "INACTIVE HOME BEACON" font-size=20 color="#ffffff"
            elif e.name == "detail":
              column width="100%" height=220 background-color="#1d4ed8" padding=20 gap=12 testId="detail-banner":
                text "Detail Active" font-size=22 color="#ffffff" testId="detail-heading"
                button id="back" press=goBack width="100%" min-height=52 background-color="#ffffff" testId="go-back":
                  text "Go Back" color="#0f172a"
            else:
              column width="100%" height=140 background-color="#0d9488" padding=20 gap=12 testId="other-banner":
                text "Other Tab Active" font-size=22 color="#ffffff" testId="other-heading"
                button press=pick("home") width="100%" min-height=52 background-color="#ffffff" testId="switch-home":
                  text "Switch Home" color="#0f172a"
"##;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExpectedRoute {
    Home,
    Detail,
    Other,
}

impl ExpectedRoute {
    fn url(self) -> &'static str {
        match self {
            Self::Home => "/",
            Self::Detail => "/detail",
            Self::Other => "/other",
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Self::Home => "Home Active",
            Self::Detail => "Detail Active",
            Self::Other => "Other Tab Active",
        }
    }

    fn inactive_headings(self) -> [&'static str; 2] {
        match self {
            Self::Home => ["Detail Active", "Other Tab Active"],
            Self::Detail => ["Home Active", "Other Tab Active"],
            Self::Other => ["Home Active", "Detail Active"],
        }
    }
}

fn is_operational_xcrun_failure(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    lower.contains("license")
        || lower.contains("xcodebuild -license")
        || lower.contains("permission denied")
        || lower.contains("not permitted")
        || lower.contains("corrupt")
        || lower.contains("cache")
        || lower.contains("i/o error")
        || lower.contains("input/output error")
        || lower.contains("exec format")
        || lower.contains("bad cpu")
        || lower.contains("simulator-unreserved")
        || lower.contains("read-only")
        || lower.contains("no space")
        || lower.contains("broken pipe")
        || lower.contains("timed out")
        || lower.contains("killed")
        || lower.contains("segfault")
        || lower.contains("segmentation fault")
        || lower.contains("abort")
        || lower.contains("is a directory")
        || lower.contains("not a directory")
        || lower.contains("too many open files")
        || lower.contains("os error 5")
        || lower.contains("os error 8")
        || lower.contains("os error 13")
}

fn is_missing_xcrun_tool(tool: &str, stderr: &str, stdout: &str) -> bool {
    if !stdout.is_empty() || is_operational_xcrun_failure(stderr) {
        return false;
    }
    let tool_lower = tool.to_ascii_lowercase();
    let expected_not_found = format!(
        "xcrun: error: unable to find utility \"{tool_lower}\", not a developer tool or in path"
    );
    let mut matched = false;
    for raw_line in stderr.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let recognized_missing = lower == expected_not_found
            || (lower.starts_with("xcrun: error: invalid active developer path (")
                && (lower.ends_with(')') || lower.contains("), missing xcrun at: ")))
            || (lower.starts_with("xcrun: error: active developer path (")
                && lower.ends_with(") does not exist"))
            || lower == "xcode-select: error: no developer tools were found, requesting install."
            || (lower.starts_with("xcode-select: error: no developer tools were found at '")
                && lower.ends_with('\''))
            || (lower.starts_with("xcode-select: error: invalid active developer path (")
                && (lower.ends_with(')') || lower.contains("), missing ")))
            || (lower.starts_with("xcode-select: error: active developer directory (")
                && lower.ends_with(") does not exist"));
        let recognized_hint = lower.starts_with("choose an option in the dialog")
            || lower.starts_with("if no developer tools are present")
            || lower.starts_with("use `sudo xcode-select --switch")
            || lower.starts_with("see `man xcode-select`")
            || lower.starts_with("xcode-select: note:");
        if recognized_missing {
            matched = true;
        } else if !recognized_hint {
            return false;
        }
    }
    matched
}

fn is_not_found_start_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("no such file or directory") || lower.contains("(os error 2)")
}

fn is_unavailable_env_error(error: &Failure, has_borrowed_override: bool) -> bool {
    if has_borrowed_override {
        return false;
    }
    let Failure::Environment(message) = error else {
        return false;
    };
    if is_operational_xcrun_failure(message) {
        return false;
    }
    if message.starts_with("cannot start simctl ") || message.starts_with("cannot start xcrun ") {
        return is_not_found_start_error(message);
    }
    message.starts_with("missing Xcode tool ") || message.starts_with("simulator requires ")
}

fn check_xcrun_tool(tool: &str) -> Result<()> {
    let output = tool_command("xcrun")
        .args(["--find", tool])
        .output()
        .map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                Failure::environment(format!("cannot start xcrun --find {tool}: {err}"))
            } else {
                Failure::Internal(format!("spawn xcrun --find {tool}: {err}"))
            }
        })?;
    if output.status.success() {
        let path = String::from_utf8(output.stdout).map_err(|err| {
            Failure::Internal(format!("xcrun --find {tool} non-UTF-8 stdout: {err}"))
        })?;
        if path.trim().is_empty() {
            return Err(Failure::Internal(format!(
                "xcrun --find {tool} returned an empty path"
            )));
        }
        return Ok(());
    }
    let stderr_lossy = String::from_utf8_lossy(&output.stderr);
    let stdout_lossy = String::from_utf8_lossy(&output.stdout);
    let detail = format!("{stderr_lossy} {stdout_lossy}").trim().to_owned();
    if output.status.code().is_some()
        && output.status.code() != Some(125)
        && output.stdout.is_empty()
        && std::str::from_utf8(&output.stderr)
            .is_ok_and(|stderr| is_missing_xcrun_tool(tool, stderr, ""))
    {
        return Err(Failure::environment(format!(
            "missing Xcode tool {tool}: {detail}"
        )));
    }
    Err(Failure::Internal(format!(
        "xcrun --find {tool} failed ({}): {detail}",
        output.status
    )))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ContentCrop {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    scale: f64,
}

impl ContentCrop {
    fn from_record(record: &Value) -> Result<Self> {
        let scale = record["scale"]
            .as_f64()
            .filter(|s| s.is_finite() && *s > 0.0)
            .ok_or("checkpoint missing positive finite screen scale")?;
        let area = record["contentArea"]
            .as_array()
            .filter(|a| a.len() == 4)
            .ok_or("checkpoint missing 4-element contentArea")?;
        let coords: std::result::Result<Vec<f64>, _> = area
            .iter()
            .map(|v| {
                v.as_f64()
                    .filter(|n| n.is_finite())
                    .ok_or("contentArea entry must be finite number")
            })
            .collect();
        let coords = coords?;
        if coords[2] <= 0.0 || coords[3] <= 0.0 {
            return Err(format!("checkpoint contentArea must be non-empty: {coords:?}").into());
        }
        Ok(Self {
            x: coords[0],
            y: coords[1],
            width: coords[2],
            height: coords[3],
            scale,
        })
    }

    fn contains_pixel(self, px_x: usize, px_y: usize) -> bool {
        let pt_x = (px_x as f64 + 0.5) / self.scale;
        let pt_y = (px_y as f64 + 0.5) / self.scale;
        pt_x >= self.x
            && pt_y >= self.y
            && pt_x < self.x + self.width
            && pt_y < self.y + self.height
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FrameCounts {
    red_beacon: usize,
    blue_banner: usize,
    teal_banner: usize,
    green_marker: usize,
    purple_marker: usize,
    amber_marker: usize,
}

fn is_red_beacon(r: u8, g: u8, b: u8) -> bool {
    r >= 185 && g <= 85 && b <= 85
}

fn is_blue_banner(r: u8, g: u8, b: u8) -> bool {
    r <= 70 && g <= 110 && b >= 180
}

fn is_teal_banner(r: u8, g: u8, b: u8) -> bool {
    r <= 50 && g >= 115 && b >= 105 && b.saturating_sub(g) <= 25 && g.saturating_sub(b) <= 35
}

fn is_green_marker(r: u8, g: u8, b: u8) -> bool {
    r <= 65 && g >= 130 && b <= 105 && g.saturating_sub(b) >= 55
}

fn is_purple_marker(r: u8, g: u8, b: u8) -> bool {
    (115..=185).contains(&r) && g <= 90 && b >= 190
}

fn is_amber_marker(r: u8, g: u8, b: u8) -> bool {
    r >= 185 && (95..=155).contains(&g) && b <= 45
}

fn tally_rgb_pixel(counts: &mut FrameCounts, r: u8, g: u8, b: u8) {
    if is_red_beacon(r, g, b) {
        counts.red_beacon += 1;
    }
    if is_blue_banner(r, g, b) {
        counts.blue_banner += 1;
    }
    if is_teal_banner(r, g, b) {
        counts.teal_banner += 1;
    }
    if is_green_marker(r, g, b) {
        counts.green_marker += 1;
    }
    if is_purple_marker(r, g, b) {
        counts.purple_marker += 1;
    }
    if is_amber_marker(r, g, b) {
        counts.amber_marker += 1;
    }
}

fn count_frame_pixels(
    pixels: &[u8],
    width: usize,
    height: usize,
    channels: usize,
    sample_bytes: usize,
    crop: Option<ContentCrop>,
) -> FrameCounts {
    let stride = channels * sample_bytes;
    assert_eq!(pixels.len(), width * height * stride);
    let mut counts = FrameCounts::default();
    for (y, row) in pixels.chunks_exact(width * stride).enumerate() {
        for (x, pixel) in row.chunks_exact(stride).enumerate() {
            if crop.is_some_and(|area| !area.contains_pixel(x, y)) {
                continue;
            }
            // PNG stores the high byte first. Check both alpha bytes before
            // reducing a 16-bit sample so 0xfffe cannot count as opaque.
            if channels == 4 && pixel[3 * sample_bytes..].iter().any(|&a| a != 255) {
                continue;
            }
            tally_rgb_pixel(
                &mut counts,
                pixel[0],
                pixel[sample_bytes],
                pixel[2 * sample_bytes],
            );
        }
    }
    counts
}

fn read_png_counts(path: &Path, crop: Option<ContentCrop>) -> Result<FrameCounts> {
    let file =
        fs::File::open(path).map_err(|e| format!("open screenshot {}: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("decode screenshot header {}: {e}", path.display()))?;
    let mut buf = vec![
        0;
        reader.output_buffer_size().ok_or_else(|| format!(
            "screenshot {} exceeds output buffer size",
            path.display()
        ))?
    ];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("decode screenshot frame {}: {e}", path.display()))?;
    let channels = match info.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        other => {
            return Err(format!(
                "screenshot {} has unsupported color type {other:?}",
                path.display()
            )
            .into());
        }
    };
    let sample_bytes = match info.bit_depth {
        png::BitDepth::Eight => 1,
        png::BitDepth::Sixteen => 2,
        other => {
            return Err(format!(
                "screenshot {} has unsupported bit depth {other:?}",
                path.display()
            )
            .into())
        }
    };
    Ok(count_frame_pixels(
        &buf[..info.buffer_size()],
        info.width as usize,
        info.height as usize,
        channels,
        sample_bytes,
        crop,
    ))
}

fn active_marker_settled(route: ExpectedRoute, counts: FrameCounts) -> bool {
    match route {
        ExpectedRoute::Home => {
            counts.green_marker >= MIN_MARKER_PIXELS
                && counts.purple_marker == 0
                && counts.amber_marker == 0
        }
        ExpectedRoute::Detail => {
            counts.purple_marker >= MIN_MARKER_PIXELS
                && counts.green_marker == 0
                && counts.amber_marker == 0
        }
        ExpectedRoute::Other => {
            counts.amber_marker >= MIN_MARKER_PIXELS
                && counts.green_marker == 0
                && counts.purple_marker == 0
        }
    }
}

fn verify_active_marker(
    route: ExpectedRoute,
    counts: FrameCounts,
    label: &str,
) -> std::result::Result<(), String> {
    if active_marker_settled(route, counts) {
        return Ok(());
    }
    Err(format!(
        "{label}: active-route compositor marker not settled for {} (green={}, purple={}, amber={})",
        route.url(),
        counts.green_marker,
        counts.purple_marker,
        counts.amber_marker
    ))
}

fn verify_route_pixels(
    route: ExpectedRoute,
    counts: FrameCounts,
    label: &str,
) -> std::result::Result<(), String> {
    verify_active_marker(route, counts, label)?;
    match route {
        ExpectedRoute::Home => {
            if counts.red_beacon < MIN_BEACON_PIXELS {
                return Err(format!(
                    "{label}: active / route did not paint home beacon ({} red pixels < {MIN_BEACON_PIXELS})",
                    counts.red_beacon
                ));
            }
            if counts.blue_banner > 0 || counts.teal_banner > 0 {
                return Err(format!(
                    "{label}: inactive route painted through active / route ({} blue, {} teal pixels)",
                    counts.blue_banner, counts.teal_banner
                ));
            }
            Ok(())
        }
        ExpectedRoute::Detail => {
            if counts.blue_banner < MIN_BANNER_PIXELS {
                return Err(format!(
                    "{label}: active /detail route banner missing ({} blue pixels < {MIN_BANNER_PIXELS})",
                    counts.blue_banner
                ));
            }
            if counts.red_beacon > 0 || counts.teal_banner > 0 {
                return Err(format!(
                    "{label}: inactive route painted through active /detail route ({} red, {} teal pixels)",
                    counts.red_beacon, counts.teal_banner
                ));
            }
            Ok(())
        }
        ExpectedRoute::Other => {
            if counts.teal_banner < MIN_BANNER_PIXELS {
                return Err(format!(
                    "{label}: active /other route banner missing ({} teal pixels < {MIN_BANNER_PIXELS})",
                    counts.teal_banner
                ));
            }
            if counts.red_beacon > 0 || counts.blue_banner > 0 {
                return Err(format!(
                    "{label}: inactive route painted through active /other route ({} red, {} blue pixels)",
                    counts.red_beacon, counts.blue_banner
                ));
            }
            Ok(())
        }
    }
}

fn label_shown(state: &Value, expected: &str) -> bool {
    state["labels"].as_array().is_some_and(|labels| {
        labels
            .iter()
            .any(|l| l["text"] == expected && l["shown"] == true)
    })
}

struct WalkFrame {
    url: String,
    first_counts: FrameCounts,
    confirmed_counts: FrameCounts,
    shot_path: PathBuf,
    confirm_path: PathBuf,
    heading_shown: bool,
    leaked_headings: Vec<&'static str>,
}

fn cleanup_walk_frames(frames: &[WalkFrame]) {
    for frame in frames {
        if !frame.shot_path.as_os_str().is_empty() {
            let _ = fs::remove_file(&frame.shot_path);
        }
        if !frame.confirm_path.as_os_str().is_empty() {
            let _ = fs::remove_file(&frame.confirm_path);
        }
    }
}

fn walk_and_measure(
    device: &mut Simulator,
    product: &Product,
    cold_url: &str,
    steps: &[Value],
    expected_routes: &[ExpectedRoute],
    seed: &str,
) -> Result<Vec<WalkFrame>> {
    assert_eq!(expected_routes.len(), steps.len() + 1);
    fs::write(
        product.bundle.join("walk.json"),
        serde_json::to_vec(steps).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    run(
        "/usr/bin/codesign",
        &strings(&["--force", "--sign", "-", product.bundle.to_str().unwrap()]),
    )?;
    device.install(product)?;
    let capture = getrandom::u64().map_err(|e| format!("choose a capture name: {e}"))?;
    let tree_name = format!("paint-through-{capture}.json");
    let mut args = vec![
        "--tree",
        &tree_name,
        "--navigation-walk",
        "walk.json",
        "--url",
        cold_url,
    ];
    if !seed.is_empty() {
        args.push("--applier-seed");
        args.push(seed);
    }
    let pid = device.start(product, &args)?;
    let mut frames = Vec::with_capacity(expected_routes.len());
    let result = (|| -> Result<()> {
        let documents = device.documents(product)?;
        for (index, &route) in expected_routes.iter().enumerate() {
            let final_state = index == steps.len();
            let checkpoint = if final_state {
                tree_name.clone()
            } else {
                format!("{tree_name}.{index}")
            };
            let record = device.tree_in(&documents, &checkpoint, pid)?;
            let crop = ContentCrop::from_record(&record)?;
            let states = record["walk"]
                .as_array()
                .ok_or_else(|| format!("checkpoint {checkpoint} missing walk array"))?;
            if states.len() != index + 1 {
                return Err(format!(
                    "checkpoint {checkpoint} recorded {} states, expected {}",
                    states.len(),
                    index + 1
                )
                .into());
            }
            let state = &states[index];
            let refusal = state["refusal"].as_str().unwrap_or("missing refusal");
            if !refusal.is_empty() {
                return Err(format!("checkpoint {checkpoint} refused: {refusal}").into());
            }
            let url = state["url"].as_str().unwrap_or("").to_owned();
            let heading_shown = label_shown(state, route.heading());
            let leaked_headings: Vec<&'static str> = route
                .inactive_headings()
                .into_iter()
                .filter(|heading| label_shown(state, heading))
                .collect();

            // Only the active marker controls readiness. Waiting for inactive pixels
            // to disappear would hide the leak. Check both captures and keep failures.
            let shot_name = format!("paint-through-{capture}-{index}.png");
            let confirm_name = format!("paint-through-{capture}-{index}-confirm.png");
            let deadline = Instant::now() + SETTLE_TIMEOUT;
            let (first_counts, confirmed_counts, shot_path, confirm_path) = loop {
                let shot_path = device.screenshot(&shot_name)?;
                let first = read_png_counts(&shot_path, Some(crop))?;
                if active_marker_settled(route, first) {
                    sleep(CONFIRM_DELAY);
                    let confirm_path = device.screenshot(&confirm_name)?;
                    let confirmed = read_png_counts(&confirm_path, Some(crop))?;
                    if active_marker_settled(route, confirmed) {
                        break (first, confirmed, shot_path, confirm_path);
                    }
                    if Instant::now() >= deadline {
                        let _ = fs::remove_file(&shot_path);
                        return Err(format!(
                            "checkpoint {checkpoint} ({}) marker unstable across confirmation (first={first:?}, confirmed={confirmed:?}; kept {})",
                            route.url(),
                            confirm_path.display()
                        )
                        .into());
                    }
                    let _ = fs::remove_file(&shot_path);
                    let _ = fs::remove_file(&confirm_path);
                } else if Instant::now() >= deadline {
                    return Err(format!(
                        "checkpoint {checkpoint} ({}) timed out waiting for active-route marker (observed {first:?}; kept {})",
                        route.url(),
                        shot_path.display()
                    )
                    .into());
                } else {
                    let _ = fs::remove_file(&shot_path);
                }
                sleep(Duration::from_millis(75));
            };
            frames.push(WalkFrame {
                url,
                first_counts,
                confirmed_counts,
                shot_path,
                confirm_path,
                heading_shown,
                leaked_headings,
            });
            if !final_state {
                fs::write(documents.join(format!("{checkpoint}.advance")), b"")
                    .map_err(|e| format!("advance {checkpoint}: {e}"))?;
            }
        }
        Ok(())
    })();
    let stop_result = device.stop(pid);
    match result {
        Ok(()) => {
            if let Err(err) = stop_result {
                cleanup_walk_frames(&frames);
                return Err(err);
            }
            Ok(frames)
        }
        Err(err) => {
            cleanup_walk_frames(&frames);
            let _ = stop_result;
            Err(err)
        }
    }
}

fn verify_walk_frames(
    frames: &[WalkFrame],
    expected_routes: &[ExpectedRoute],
    label: &str,
) -> std::result::Result<(), String> {
    if frames.len() != expected_routes.len() {
        return Err(format!(
            "{label}: expected {} frames, captured {}",
            expected_routes.len(),
            frames.len()
        ));
    }
    for (index, (frame, &route)) in frames.iter().zip(expected_routes).enumerate() {
        if frame.url != route.url() {
            return Err(format!(
                "{label} step {index}: expected url {}, observed {} (kept {})",
                route.url(),
                frame.url,
                frame.confirm_path.display()
            ));
        }
        if !frame.heading_shown {
            return Err(format!(
                "{label} step {index}: expected heading {:?} shown on {} (kept {})",
                route.heading(),
                route.url(),
                frame.confirm_path.display()
            ));
        }
        if !frame.leaked_headings.is_empty() {
            return Err(format!(
                "{label} step {index}: inactive route heading(s) {:?} shown on {} (kept {})",
                frame.leaked_headings,
                route.url(),
                frame.confirm_path.display()
            ));
        }
        verify_route_pixels(
            route,
            frame.first_counts,
            &format!("{label} step {index} initial"),
        )
        .map_err(|err| format!("{err} (kept {})", frame.shot_path.display()))?;
        verify_route_pixels(
            route,
            frame.confirmed_counts,
            &format!("{label} step {index} confirmed"),
        )
        .map_err(|err| format!("{err} (kept {})", frame.confirm_path.display()))?;
    }
    Ok(())
}

fn seeded_refusal(frame: &WalkFrame, route: ExpectedRoute) -> String {
    let url = route.url();
    assert_eq!(frame.url, url);
    assert!(
        frame.heading_shown,
        "missing active heading on seeded {url}"
    );
    let counts = frame.confirmed_counts;
    let refusal = verify_route_pixels(route, counts, &format!("seeded {url}"))
        .expect_err("the seed must expose an inactive route");
    assert!(
        refusal.contains(&format!(
            "inactive route painted through active {url} route"
        )),
        "{refusal}"
    );
    // Home exposes the other tab. Both destinations expose the home beacon.
    let leaked = match route {
        ExpectedRoute::Home => counts.teal_banner >= MIN_BANNER_PIXELS,
        ExpectedRoute::Detail | ExpectedRoute::Other => counts.red_beacon >= MIN_BEACON_PIXELS,
    };
    assert!(
        leaked,
        "insufficient inactive pixels on seeded {url}: {counts:?}"
    );
    refusal
}

#[path = "defect_inactive_route_paint_through/host_tests.rs"]
mod host_tests;

#[test]
#[ignore = "builds and compares live iOS Simulator screenshots across active routes and seeded inactive-route paint-through"]
fn ios_sim_inactive_route_does_not_paint_through() -> Result<()> {
    host_tests::run_all();

    let has_borrowed_override = std::env::var_os("EXACT_TEST_BOOTED_SIMULATOR").is_some();
    let check_prereqs = || -> Result<()> {
        check_xcrun_tool("simctl")?;
        check_xcrun_tool("xcodebuild")?;
        let inventory = simulator::simctl(simulator::INVENTORY_ARGS)?;
        simulator::pin().validate(&inventory)?;
        Ok(())
    };
    if let Err(error) = check_prereqs() {
        if is_unavailable_env_error(&error, has_borrowed_override) {
            eprintln!("iOS simulator unavailable (exit 77): {error}");
            std::process::exit(77);
        }
        return Err(error);
    }

    let stage = tempfile::tempdir().map_err(|e| format!("create fixture tempdir: {e}"))?;
    let source = stage.path().join("app.contract");
    fs::write(&source, PAINT_PROBE_APP).map_err(|e| e.to_string())?;
    fs::copy(
        root().join("apps/hello/app.json"),
        stage.path().join("app.json"),
    )
    .map_err(|e| e.to_string())?;

    let app_name = "inactive-route-paint-through";
    build::prebuild(true)?;
    let release_product = build::build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        app_name,
        &source,
    )?;
    let dev_product = build::build_app_from(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        app_name,
        &source,
    )?;

    let mut device = match Simulator::create() {
        Ok(device) => device,
        Err(error) if is_unavailable_env_error(&error, has_borrowed_override) => {
            eprintln!("iOS simulator unavailable (exit 77): {error}");
            drop(stage);
            std::process::exit(77);
        }
        Err(error) => return Err(error),
    };
    let walk_steps = [
        json!({"press": "Open Detail"}),
        json!({"press": "Go Back"}),
        json!({"press": "Switch Other"}),
        json!({"press": "Switch Home"}),
    ];
    let walk_routes = [
        ExpectedRoute::Home,
        ExpectedRoute::Detail,
        ExpectedRoute::Home,
        ExpectedRoute::Other,
        ExpectedRoute::Home,
    ];

    for (mode, product) in [("release", &release_product), ("development", &dev_product)] {
        let live_frames =
            walk_and_measure(&mut device, product, "/", &walk_steps, &walk_routes, "")?;
        verify_walk_frames(&live_frames, &walk_routes, &format!("{mode} live walk"))?;
        cleanup_walk_frames(&live_frames);

        for &cold in &[ExpectedRoute::Detail, ExpectedRoute::Other] {
            let cold_frames = walk_and_measure(&mut device, product, cold.url(), &[], &[cold], "")?;
            verify_walk_frames(
                &cold_frames,
                &[cold],
                &format!("{mode} cold {}", cold.url()),
            )?;
            cleanup_walk_frames(&cold_frames);
        }
    }

    let seeded_detail_steps = [json!({"press": "Open Detail"})];
    let seeded_detail_routes = [ExpectedRoute::Home, ExpectedRoute::Detail];
    let release_seed_ignored = walk_and_measure(
        &mut device,
        &release_product,
        "/",
        &seeded_detail_steps,
        &seeded_detail_routes,
        SEED_NAME,
    )?;
    verify_walk_frames(
        &release_seed_ignored,
        &seeded_detail_routes,
        "release ignores --applier-seed",
    )?;
    cleanup_walk_frames(&release_seed_ignored);

    let seeded_detail_frames = walk_and_measure(
        &mut device,
        &dev_product,
        "/",
        &seeded_detail_steps,
        &seeded_detail_routes,
        SEED_NAME,
    )?;
    let home_refusal = seeded_refusal(&seeded_detail_frames[0], ExpectedRoute::Home);
    let detail_refusal = seeded_refusal(&seeded_detail_frames[1], ExpectedRoute::Detail);
    cleanup_walk_frames(&seeded_detail_frames);

    let seeded_other_steps = [json!({"press": "Switch Other"})];
    let seeded_other_routes = [ExpectedRoute::Home, ExpectedRoute::Other];
    let seeded_other_frames = walk_and_measure(
        &mut device,
        &dev_product,
        "/",
        &seeded_other_steps,
        &seeded_other_routes,
        SEED_NAME,
    )?;
    let other_refusal = seeded_refusal(&seeded_other_frames[1], ExpectedRoute::Other);
    cleanup_walk_frames(&seeded_other_frames);

    device.delete()?;

    eprintln!();
    eprintln!(
        "seed refused: ios-inactive-route-paint-through :: {home_refusal}; {detail_refusal}; {other_refusal}"
    );
    Ok(())
}
