//! Seeded defect witness for `dropped-back-or-dismissal-focus-android` (`LLP 1207` D7):
//! builds a real Android hybrid ARM64 APK (`org.exact.focusprobe`), installs and launches it on an
//! attached Android emulator, focuses `field-b` (the second native `ExactEditText` on `/`), pushes
//! `/detail`, focuses and edits `detail-field`, presses `KEYCODE_BACK`, and verifies via
//! outside-process `uiautomator dump` AND live `input text` delivery that input focus returns to
//! `field-b` (neither dropped to the root canvas nor shifted to `field-a`). It then opens a native
//! modal `<dialog>` while marking the home content `inert`, dismisses it via `KEYCODE_BACK`, and
//! verifies `field-b` again regains focus and receives keystrokes.
//!
//! Finally, it repackages an out-of-band seeded APK whose temporary `ExactFieldHost.kt` copy omits
//! focus restoration, runs the same live journey on the emulator, and asserts the restored-element
//! check refuses the seeded focus drop.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const PKG: &str = "org.exact.focusprobe";
const DUMP_PATH: &str = "/sdcard/exact-focus-probe.xml";
const SEED_NAME: &str = "android-dropped-back-or-dismissal-focus";

const FOCUS_PROBE_APP: &str = r##"
routes nav:
  home "/" HomePage:
    detail "/detail" DetailPage
  notfound NotFound

component App:
  view:
    main width="100%" height="100%" navigationBack="back":
      outlet

component HomePage:
  state fieldA = ""
  state fieldB = ""
  state modalOpen = false
  state focusCountB = 0

  action editA(v: string):
    fieldA = v
  action editB(v: string):
    fieldB = v
  action onFocusB:
    focusCountB = focusCountB + 1
  action openDetail:
    nav = push(nav, "/detail")
  action openModal:
    modalOpen = true
  action closeModal:
    modalOpen = false

  view:
    column position="absolute" inset=0 box-sizing="border-box" background-color="-exact-background" padding=24 gap=16:
      column width="100%" gap=12 inert=modalOpen:
        text "Home Focus" role="heading" aria-level=1 font-size=22 testId="home-hdr"
        input value=fieldA input=editA autocapitalize="none" placeholder="Field A" aria-label="Field A" width="18rem" height=52 background-color="-exact-secondary-grouped-background" testId="field-a"
        input value=fieldB input=editB focus=onFocusB autocapitalize="none" placeholder="Field B" aria-label="Field B" width="18rem" height=52 background-color="-exact-secondary-grouped-background" testId="field-b"
        button press=openDetail width="14rem" height=52 background-color="AccentColor" testId="open-detail":
          text "Open Detail" color="-exact-label"
        button commandfor="confirm-sheet" command="show-modal" press=openModal width="14rem" height=52 background-color="-exact-fill" testId="open-modal":
          text "Open Modal" color="-exact-label"
        text `Focus | a=${fieldA} | b=${fieldB} | bf=${focusCountB} | m=${modalOpen ? 1 : 0}` font-size=15 testId="home-state"
      dialog id="confirm-sheet" closedby="any" close=closeModal width="20rem" height=240 background-color="-exact-secondary-grouped-background" testId="confirm-sheet":
        column width="100%" height="100%" box-sizing="border-box" padding=20 gap=12:
          text "Confirm Modal" role="heading" aria-level=2 font-size=20 testId="modal-hdr"
          button commandfor="confirm-sheet" command="close" width="12rem" height=48 background-color="-exact-fill" testId="close-modal":
            text "Dismiss Modal" color="-exact-label"

component DetailPage:
  state detailText = ""

  action editDetail(v: string):
    detailText = v

  view:
    column position="absolute" inset=0 box-sizing="border-box" background-color="-exact-background" padding=24 gap=16:
      text "Detail Route" role="heading" aria-level=1 font-size=22 testId="detail-hdr"
      input value=detailText input=editDetail autocapitalize="none" placeholder="Detail Field" aria-label="Detail Field" width="18rem" height=52 background-color="-exact-secondary-grouped-background" testId="detail-field"
      text `Detail | d=${detailText}` font-size=15 testId="detail-state"

component NotFound:
  view:
    text "Not Found"
"##;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
}

fn adb(serial: &str, args: &[&str]) -> (bool, String, String) {
    let out = Command::new("adb")
        .arg("-s")
        .arg(serial)
        .args(args)
        .output()
        .expect("invoke adb");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn pick_available_device() -> String {
    if let Ok(serial) = std::env::var("EXACT_ANDROID_SERIAL") {
        let trimmed = serial.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    let out = Command::new("adb")
        .arg("devices")
        .output()
        .expect("run adb devices");
    assert!(
        out.status.success(),
        "adb devices failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut online: Vec<String> = Vec::new();
    for line in stdout.lines().skip(1) {
        let mut parts = line.split_whitespace();
        if let (Some(serial), Some("device")) = (parts.next(), parts.next()) {
            online.push(serial.to_owned());
        }
    }
    if online.is_empty() {
        eprintln!(
            "Android emulator unavailable (exit 77): no online device in `adb devices`:\n{stdout}"
        );
        std::process::exit(77);
    }
    for serial in &online {
        let (ok, dump, _) = adb(serial, &["shell", "dumpsys", "accessibility"]);
        if ok && !dump.contains("Ui Automation[") {
            return serial.clone();
        }
    }
    eprintln!(
        "Android emulator unavailable (exit 77): every online device ({online:?}) holds a foreign UiAutomation connection"
    );
    std::process::exit(77);
}

struct TempStage(PathBuf);

impl TempStage {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp stage dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempStage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct InstalledApk {
    serial: String,
    pkg: String,
}

impl Drop for InstalledApk {
    fn drop(&mut self) {
        let _ = adb(&self.serial, &["shell", "am", "force-stop", &self.pkg]);
        let _ = adb(&self.serial, &["shell", "rm", "-f", DUMP_PATH]);
        let _ = adb(&self.serial, &["uninstall", &self.pkg]);
    }
}

#[derive(Clone, Debug)]
struct AxNode {
    resource_id: String,
    class: String,
    text: String,
    focused: bool,
    bounds: (i32, i32, i32, i32),
}

impl AxNode {
    fn center(&self) -> (i32, i32) {
        (
            (self.bounds.0 + self.bounds.2) / 2,
            (self.bounds.1 + self.bounds.3) / 2,
        )
    }
}

fn decode_xml_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn parse_bounds(raw: &str) -> Option<(i32, i32, i32, i32)> {
    let trimmed = raw.strip_prefix('[')?.strip_suffix(']')?;
    let (a, b) = trimmed.split_once("][")?;
    let (x1, y1) = a.split_once(',')?;
    let (x2, y2) = b.split_once(',')?;
    Some((
        x1.parse().ok()?,
        y1.parse().ok()?,
        x2.parse().ok()?,
        y2.parse().ok()?,
    ))
}

fn parse_uiautomator_nodes(xml: &str) -> Vec<AxNode> {
    let mut nodes = Vec::new();
    let mut cursor = xml;
    while let Some(pos) = cursor.find("<node ") {
        let rest = &cursor[pos + 6..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        cursor = &rest[end + 1..];

        let mut attrs: BTreeMap<String, String> = BTreeMap::new();
        let bytes = tag.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
                i += 1;
            }
            let key_start = i;
            while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() || bytes[i] != b'=' {
                break;
            }
            let key = &tag[key_start..i];
            i += 1;
            if i >= bytes.len() || bytes[i] != b'"' {
                break;
            }
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let val = decode_xml_entities(&tag[val_start..i]);
            if i < bytes.len() {
                i += 1;
            }
            attrs.insert(key.to_owned(), val);
        }

        let bounds = attrs
            .get("bounds")
            .and_then(|b| parse_bounds(b))
            .unwrap_or((0, 0, 0, 0));
        nodes.push(AxNode {
            resource_id: attrs.remove("resource-id").unwrap_or_default(),
            class: attrs.remove("class").unwrap_or_default(),
            text: attrs.remove("text").unwrap_or_default(),
            focused: attrs.get("focused").map(String::as_str) == Some("true"),
            bounds,
        });
    }
    nodes
}

fn dump_tree(serial: &str) -> Vec<AxNode> {
    let (ok, out, err) = adb(serial, &["shell", "uiautomator", "dump", DUMP_PATH]);
    assert!(
        ok && (out.contains("UI hierchary dumped") || out.contains("dumped to")),
        "uiautomator dump failed on {serial}: stdout={out:?} stderr={err:?}"
    );
    let (ok, xml, err) = adb(serial, &["shell", "cat", DUMP_PATH]);
    assert!(ok, "cat {DUMP_PATH} failed: {err}");
    parse_uiautomator_nodes(&xml)
}

fn wait_for_tree(
    serial: &str,
    timeout: Duration,
    pred: impl Fn(&[AxNode]) -> bool,
) -> Result<Vec<AxNode>, Vec<AxNode>> {
    let deadline = Instant::now() + timeout;
    let mut last = Vec::new();
    while Instant::now() < deadline {
        let nodes = dump_tree(serial);
        if pred(&nodes) {
            return Ok(nodes);
        }
        last = nodes;
        thread::sleep(Duration::from_millis(200));
    }
    Err(last)
}

fn find_by_id<'a>(nodes: &'a [AxNode], id: &str) -> Option<&'a AxNode> {
    let full = format!("{PKG}:id/{id}");
    nodes.iter().find(|n| n.resource_id == full)
}

fn tap(serial: &str, x: i32, y: i32) {
    let xs = x.to_string();
    let ys = y.to_string();
    let (ok, out, err) = adb(serial, &["shell", "input", "tap", &xs, &ys]);
    assert!(ok, "adb input tap {x} {y} failed: {out} {err}");
}

fn input_text(serial: &str, text: &str) {
    let (ok, out, err) = adb(serial, &["shell", "input", "text", text]);
    assert!(ok, "adb input text {text:?} failed: {out} {err}");
}

fn press_back(serial: &str) {
    let (ok, out, err) = adb(serial, &["shell", "input", "keyevent", "4"]);
    assert!(ok, "adb KEYCODE_BACK failed: {out} {err}");
}

fn ime_is_shown(serial: &str) -> bool {
    let (ok, dump, _) = adb(serial, &["shell", "dumpsys", "input_method"]);
    ok && dump.contains("mInputShown=true")
}

fn dismiss_ime_if_shown(serial: &str) {
    if !ime_is_shown(serial) {
        return;
    }
    press_back(serial);
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && ime_is_shown(serial) {
        thread::sleep(Duration::from_millis(150));
    }
}

fn install_and_launch(serial: &str, apk: &Path) {
    let _ = adb(serial, &["shell", "am", "force-stop", PKG]);
    let (ok, out, err) = adb(serial, &["install", "-r", apk.to_str().unwrap()]);
    assert!(ok, "adb install failed on {serial}: {out} {err}");
    let (ok, out, err) = adb(
        serial,
        &[
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            &format!("{PKG}/exact.android.ExactActivity"),
        ],
    );
    assert!(ok, "am start failed on {serial}: {out} {err}");
}

fn drive_focus_journey(serial: &str, apk: &Path) -> Result<(), String> {
    install_and_launch(serial, apk);

    // 1. Wait for home route with both native EditText fields mounted.
    let initial = wait_for_tree(serial, Duration::from_secs(15), |nodes| {
        find_by_id(nodes, "field-a").is_some()
            && find_by_id(nodes, "field-b").is_some()
            && find_by_id(nodes, "open-detail").is_some()
            && find_by_id(nodes, "open-modal").is_some()
            && find_by_id(nodes, "home-state")
                .is_some_and(|n| n.text == "Focus | a= | b= | bf=0 | m=0")
    })
    .map_err(|last| format!("initial home tree did not mount: {last:#?}"))?;

    let field_b = find_by_id(&initial, "field-b").expect("field-b");
    if field_b.class != "android.widget.EditText" {
        return Err(format!(
            "field-b must mount android.widget.EditText, got {}",
            field_b.class
        ));
    }

    // 2. Focus field-b (second field, NOT field-a) and type "alpha".
    let (bx, by) = field_b.center();
    tap(serial, bx, by);
    let focused_b = wait_for_tree(serial, Duration::from_secs(8), |nodes| {
        find_by_id(nodes, "field-b").is_some_and(|n| n.focused)
    })
    .map_err(|last| format!("field-b did not gain focus after tap: {last:#?}"))?;

    if find_by_id(&focused_b, "field-a").is_some_and(|n| n.focused) {
        return Err("field-a unexpectedly focused before push".to_owned());
    }

    input_text(serial, "alpha");
    let after_alpha = wait_for_tree(serial, Duration::from_secs(8), |nodes| {
        find_by_id(nodes, "field-b").is_some_and(|n| n.text == "alpha" && n.focused)
            && find_by_id(nodes, "home-state")
                .is_some_and(|n| n.text == "Focus | a= | b=alpha | bf=1 | m=0")
    })
    .map_err(|last| format!("typing into field-b failed: {last:#?}"))?;

    // 3. Push /detail while field-b holds focus, then focus and edit detail-field.
    let (dx, dy) = find_by_id(&after_alpha, "open-detail")
        .expect("open-detail")
        .center();
    tap(serial, dx, dy);
    let detail_tree = wait_for_tree(serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "detail-hdr").is_some()
            && find_by_id(nodes, "detail-field").is_some()
            && find_by_id(nodes, "field-b").is_none()
    })
    .map_err(|last| format!("pushing /detail did not cover home route: {last:#?}"))?;

    let (dfx, dfy) = find_by_id(&detail_tree, "detail-field")
        .expect("detail-field")
        .center();
    tap(serial, dfx, dfy);
    wait_for_tree(serial, Duration::from_secs(8), |nodes| {
        find_by_id(nodes, "detail-field").is_some_and(|n| n.focused)
    })
    .map_err(|last| format!("detail-field did not gain focus: {last:#?}"))?;

    input_text(serial, "sub");
    wait_for_tree(serial, Duration::from_secs(8), |nodes| {
        find_by_id(nodes, "detail-field").is_some_and(|n| n.text == "sub")
            && find_by_id(nodes, "detail-state").is_some_and(|n| n.text == "Detail | d=sub")
    })
    .map_err(|last| format!("typing into detail-field failed: {last:#?}"))?;

    // 4. Dismiss the soft keyboard if shown, then press Back to pop /detail and return to /.
    //    Verify restored focus on field-b.
    dismiss_ime_if_shown(serial);
    press_back(serial);
    let after_back = wait_for_tree(serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "home-hdr").is_some()
            && find_by_id(nodes, "field-a").is_some()
            && find_by_id(nodes, "field-b").is_some()
            && find_by_id(nodes, "detail-field").is_none()
    })
    .map_err(|last| format!("Back did not return to home route: {last:#?}"))?;

    let back_settled = if find_by_id(&after_back, "field-b").is_some_and(|n| n.focused) {
        after_back
    } else {
        wait_for_tree(serial, Duration::from_millis(800), |nodes| {
            find_by_id(nodes, "field-b").is_some_and(|n| n.focused)
        })
        .unwrap_or(after_back)
    };

    let fa_after_back = find_by_id(&back_settled, "field-a").expect("field-a after back");
    let fb_after_back = find_by_id(&back_settled, "field-b").expect("field-b after back");
    if fa_after_back.focused {
        return Err("Back restored focus to wrong element field-a instead of field-b".to_owned());
    }
    if !fb_after_back.focused {
        return Err(
            "Back dropped focus off field-b onto the root view instead of restoring field-b"
                .to_owned(),
        );
    }

    // Confirm real keystrokes go directly to restored field-b without re-tapping it.
    input_text(serial, "_back");
    let after_back_type = wait_for_tree(serial, Duration::from_secs(6), |nodes| {
        find_by_id(nodes, "field-b").is_some_and(|n| n.text == "alpha_back" && n.focused)
            && find_by_id(nodes, "home-state")
                .is_some_and(|n| n.text.starts_with("Focus | a= | b=alpha_back | bf="))
    })
    .map_err(|last| {
        format!("Back dropped focus off field-b: live keystrokes did not reach field-b ({last:#?})")
    })?;

    if find_by_id(&after_back_type, "field-a")
        .is_some_and(|n| !n.text.is_empty() && n.text != "Field A")
    {
        return Err("post-Back keystrokes leaked into field-a".to_owned());
    }

    // 5. Open native modal <dialog> (marking home column inert) while field-b holds focus,
    //    dismiss it via KEYCODE_BACK, and verify focus restores to field-b.
    let (mx, my) = find_by_id(&after_back_type, "open-modal")
        .expect("open-modal")
        .center();
    tap(serial, mx, my);
    wait_for_tree(serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "modal-hdr").is_some() && find_by_id(nodes, "close-modal").is_some()
    })
    .map_err(|last| format!("modal <dialog> did not present: {last:#?}"))?;

    press_back(serial);
    let after_dismiss = wait_for_tree(serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "modal-hdr").is_none()
            && find_by_id(nodes, "home-hdr").is_some()
            && find_by_id(nodes, "field-b").is_some()
            && find_by_id(nodes, "home-state").is_some_and(|n| n.text.ends_with("| m=0"))
    })
    .map_err(|last| format!("modal <dialog> did not dismiss on Back: {last:#?}"))?;

    let dismiss_settled = if find_by_id(&after_dismiss, "field-b").is_some_and(|n| n.focused) {
        after_dismiss
    } else {
        wait_for_tree(serial, Duration::from_millis(800), |nodes| {
            find_by_id(nodes, "field-b").is_some_and(|n| n.focused)
        })
        .unwrap_or(after_dismiss)
    };

    let fa_after_dismiss = find_by_id(&dismiss_settled, "field-a").expect("field-a after dismiss");
    let fb_after_dismiss = find_by_id(&dismiss_settled, "field-b").expect("field-b after dismiss");
    if fa_after_dismiss.focused {
        return Err(
            "Modal dismissal restored focus to wrong element field-a instead of field-b".to_owned(),
        );
    }
    if !fb_after_dismiss.focused {
        return Err(
            "Modal dismissal dropped focus off field-b onto the root view instead of restoring field-b"
                .to_owned(),
        );
    }

    input_text(serial, "_dlg");
    let after_dismiss_type = wait_for_tree(serial, Duration::from_secs(6), |nodes| {
        find_by_id(nodes, "field-b").is_some_and(|n| n.text == "alpha_back_dlg" && n.focused)
            && find_by_id(nodes, "home-state")
                .is_some_and(|n| n.text.starts_with("Focus | a= | b=alpha_back_dlg | bf="))
    })
    .map_err(|last| {
        format!(
            "Modal dismissal dropped focus off field-b: live keystrokes did not reach field-b ({last:#?})"
        )
    })?;

    if find_by_id(&after_dismiss_type, "field-a")
        .is_some_and(|n| !n.text.is_empty() && n.text != "Field A")
    {
        return Err("post-dismissal keystrokes leaked into field-a".to_owned());
    }

    Ok(())
}

#[test]
#[ignore = "builds and drives unseeded and seeded Android hybrid APKs on an attached Android emulator"]
fn android_dropped_back_or_dismissal_focus_and_seeded_regression() {
    let root = repo_root();
    let serial = pick_available_device();

    let stage = TempStage::new("exact-android-focus-probe");
    let app_dir = stage.path().join("focus-probe-app");
    fs::create_dir_all(&app_dir).expect("create probe app dir");
    fs::write(
        app_dir.join("app.json"),
        format!(
            "{{\n  \"app\": {{\n    \"id\": \"{PKG}\",\n    \"name\": \"Focus Probe\"\n  }}\n}}\n"
        ),
    )
    .expect("write app.json");
    fs::write(app_dir.join("app.contract"), FOCUS_PROBE_APP).expect("write app.contract");

    // 1. Build the real unseeded ARM64 release APK outside the repository tree.
    let unseeded_apk = stage.path().join("focus-probe-unseeded.apk");
    let build_out = Command::new(root.join("android/hybrid/build.sh"))
        .current_dir(&root)
        .arg(&app_dir)
        .args([
            "--out",
            unseeded_apk.to_str().unwrap(),
            "--profile",
            "release",
        ])
        .output()
        .expect("run android/hybrid/build.sh");
    assert!(
        build_out.status.success(),
        "android/hybrid/build.sh failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build_out.stdout),
        String::from_utf8_lossy(&build_out.stderr),
    );
    assert!(
        unseeded_apk.is_file(),
        "expected unseeded APK at {}",
        unseeded_apk.display()
    );

    let _installed = InstalledApk {
        serial: serial.clone(),
        pkg: PKG.to_owned(),
    };

    // 2. Drive the unseeded APK live on the emulator and assert focus restores across both
    //    route Back and modal <dialog> dismissal.
    drive_focus_journey(&serial, &unseeded_apk)
        .expect("unseeded Android APK must restore focus on Back and modal dismissal");

    // 3. Build an out-of-band seeded APK (temporary mutated copy of ExactFieldHost.kt dropping
    //    focus restoration) reusing the compiled native library and resources.
    let seeded_apk = stage.path().join("focus-probe-seeded.apk");
    build_seeded_dropped_focus_apk(&root, stage.path(), &unseeded_apk, &seeded_apk);

    // 4. Drive the seeded APK live on the emulator and verify the restored-element check refuses
    //    the seeded focus loss.
    let seed_err = drive_focus_journey(&serial, &seeded_apk)
        .expect_err("seeded APK that drops Back focus restoration must be refused");
    assert!(
        seed_err.contains("Back dropped focus off field-b onto the root view"),
        "unexpected seeded refusal diagnostic: {seed_err}"
    );
    eprintln!("seed refused: android-dropped-back-or-dismissal-focus :: {seed_err}");
    assert_eq!(SEED_NAME, "android-dropped-back-or-dismissal-focus");
}

fn latest_child_dir(parent: &Path, prefix: Option<&str>) -> PathBuf {
    let mut dirs: Vec<PathBuf> = fs::read_dir(parent)
        .unwrap_or_else(|e| panic!("read_dir {}: {e}", parent.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_dir()
                && prefix.is_none_or(|pfx| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(pfx))
                })
        })
        .collect();
    dirs.sort_by(|a, b| {
        let an = a.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let bn = b.file_name().and_then(|n| n.to_str()).unwrap_or("");
        an.len().cmp(&bn.len()).then_with(|| an.cmp(bn))
    });
    dirs.pop()
        .unwrap_or_else(|| panic!("no matching subdirectory under {}", parent.display()))
}

fn find_android_sdk() -> PathBuf {
    if let Ok(home) = std::env::var("ANDROID_HOME") {
        let p = PathBuf::from(home);
        if p.is_dir() {
            return p;
        }
    }
    let home = std::env::var("HOME").expect("HOME env");
    let mac = PathBuf::from(&home).join("Library/Android/sdk");
    if mac.is_dir() {
        return mac;
    }
    PathBuf::from(&home).join("Android/Sdk")
}

fn find_kotlin_toolchain() -> (Option<PathBuf>, PathBuf, Option<String>) {
    let home = std::env::var("HOME").expect("HOME env");
    let studio_kotlinc = PathBuf::from(
        "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/bin/kotlinc",
    );
    let local_kotlinc = PathBuf::from(&home).join(".local/kotlinc/bin/kotlinc");
    let kotlinc = std::env::var("KOTLINC")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| studio_kotlinc.is_file().then_some(studio_kotlinc))
        .or_else(|| local_kotlinc.is_file().then_some(local_kotlinc))
        .or_else(|| {
            Command::new("which")
                .arg("kotlinc")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
                .filter(|p| p.is_file())
        });

    let studio_stdlib = PathBuf::from(
        "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/lib/kotlin-stdlib.jar",
    );
    let mut stdlib = std::env::var("KOTLIN_STDLIB")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| studio_stdlib.is_file().then_some(studio_stdlib));

    if stdlib.is_none() {
        if let Some(ref k) = kotlinc {
            if let Some(kroot) = k.parent().and_then(Path::parent) {
                let candidate = kroot.join("lib/kotlin-stdlib.jar");
                if candidate.is_file() {
                    stdlib = Some(candidate);
                }
            }
        }
    }

    let gradle_cache = PathBuf::from(&home).join(".gradle/caches/modules-2/files-2.1");
    let mut compiler_cp: Option<String> = None;
    if stdlib.is_none() {
        stdlib = find_latest_jar(
            &gradle_cache.join("org.jetbrains.kotlin/kotlin-stdlib"),
            "kotlin-stdlib-",
        );
    }
    let stdlib_path = stdlib.expect("locate kotlin-stdlib.jar");
    if kotlinc.is_none() {
        let compiler_jar = find_latest_jar(
            &gradle_cache.join("org.jetbrains.kotlin/kotlin-compiler-embeddable"),
            "kotlin-compiler-embeddable-",
        )
        .expect("locate kotlinc or kotlin-compiler-embeddable jar");
        let mut parts = vec![
            compiler_jar.to_string_lossy().into_owned(),
            stdlib_path.to_string_lossy().into_owned(),
        ];
        for (sub, pfx) in [
            (
                "org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm",
                "kotlinx-coroutines-core-jvm-",
            ),
            (
                "org.jetbrains.kotlin/kotlin-script-runtime",
                "kotlin-script-runtime-",
            ),
            ("org.jetbrains.kotlin/kotlin-reflect", "kotlin-reflect-"),
            ("org.jetbrains/annotations", "annotations-"),
        ] {
            if let Some(jar) = find_latest_jar(&gradle_cache.join(sub), pfx) {
                parts.push(jar.to_string_lossy().into_owned());
            }
        }
        compiler_cp = Some(parts.join(":"));
    }
    (kotlinc, stdlib_path, compiler_cp)
}

fn find_latest_jar(dir: &Path, prefix: &str) -> Option<PathBuf> {
    let mut found = Vec::new();
    collect_jars(dir, prefix, &mut found);
    found.sort();
    found.pop()
}

fn collect_jars(dir: &Path, prefix: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_jars(&p, prefix, out);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if name.starts_with(prefix)
                && name.ends_with(".jar")
                && !name.ends_with("-sources.jar")
                && !name.ends_with("-javadoc.jar")
            {
                out.push(p);
            }
        }
    }
}

fn build_seeded_dropped_focus_apk(root: &Path, stage: &Path, unseeded_apk: &Path, out_apk: &Path) {
    let sdk = find_android_sdk();
    let build_tools = latest_child_dir(&sdk.join("build-tools"), None);
    let platform = latest_child_dir(&sdk.join("platforms"), Some("android-"));
    let android_jar = platform.join("android.jar");
    let (kotlinc, kotlin_stdlib, compiler_cp) = find_kotlin_toolchain();

    let seed_work = stage.join("seed-work");
    let seed_classes = seed_work.join("classes");
    let seed_dex = seed_work.join("dex");
    fs::create_dir_all(&seed_classes).expect("mkdir seed classes");
    fs::create_dir_all(&seed_dex).expect("mkdir seed dex");

    // Mutate only a temporary out-of-band copy of ExactFieldHost.kt to drop focus restoration.
    let java_dir = root.join("android/hybrid/app/src/main/java/exact/android");
    let orig_field_host =
        fs::read_to_string(java_dir.join("ExactFieldHost.kt")).expect("read ExactFieldHost.kt");
    let seeded_field_host = orig_field_host
        .replace(
            "restoreSavedFocusIfEligible(live)",
            "// seeded: omit Back/dismissal focus restoration",
        )
        .replace(
            "restoreSavedFocusIfEligible(bindings.keys)",
            "// seeded: omit deferred focus restoration",
        )
        .replace(
            "applyRestoredFocus(binding, saved.selectionStart, saved.selectionEnd)",
            "// seeded: omit direct dialog focus restoration",
        );
    assert_ne!(
        orig_field_host, seeded_field_host,
        "out-of-band seed must mutate ExactFieldHost.kt focus restoration"
    );
    let seeded_kt = seed_work.join("ExactFieldHost.kt");
    fs::write(&seeded_kt, seeded_field_host).expect("write seeded ExactFieldHost.kt");

    // Collect the same Kotlin source set used by build.sh for a dialog-enabled hybrid APK
    // (no images/video/fonts/tier2/clock/world), substituting the seeded ExactFieldHost.kt.
    let mut kt_sources: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(&java_dir).expect("read exact/android dir") {
        let p = entry.expect("dir entry").path();
        if p.extension().and_then(|e| e.to_str()) != Some("kt") {
            continue;
        }
        let base = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(
            base,
            "ExactFieldHost.kt" | "ExactDialogHostStub.kt" | "Tier2Shaper.kt"
        ) {
            continue;
        }
        kt_sources.push(p);
    }
    kt_sources.push(seeded_kt);
    kt_sources.push(java_dir.join("dialogs/ExactDialogHost.kt"));
    kt_sources.push(java_dir.join("dialogs/SheetDetentState.kt"));
    kt_sources.push(java_dir.join("dialogs/SheetPredictiveBackState.kt"));

    let compile_cp = format!(
        "{}:{}:{}",
        android_jar.display(),
        kotlin_stdlib.display(),
        seed_classes.display()
    );
    let mut kcmd = if let Some(cp) = compiler_cp {
        let mut c = Command::new("java");
        c.args([
            "-cp",
            &cp,
            "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler",
            "-jvm-target",
            "17",
            "-no-stdlib",
            "-no-reflect",
            "-classpath",
            &compile_cp,
            "-d",
            seed_classes.to_str().unwrap(),
        ]);
        c
    } else {
        let mut c = Command::new(kotlinc.expect("kotlinc"));
        c.args([
            "-jvm-target",
            "17",
            "-no-reflect",
            "-classpath",
            &compile_cp,
            "-d",
            seed_classes.to_str().unwrap(),
        ]);
        c
    };
    for src in &kt_sources {
        kcmd.arg(src);
    }
    let kout = kcmd.output().expect("compile seeded Kotlin");
    assert!(
        kout.status.success(),
        "seeded Kotlin compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&kout.stdout),
        String::from_utf8_lossy(&kout.stderr)
    );

    let classes_jar = seed_work.join("seeded-classes.jar");
    let zjar = Command::new("zip")
        .current_dir(&seed_classes)
        .args(["-q", "-r", classes_jar.to_str().unwrap(), "."])
        .output()
        .expect("zip seeded classes");
    assert!(zjar.status.success(), "zip seeded classes failed");

    let d8_out = Command::new(build_tools.join("d8"))
        .args([
            "--release",
            "--min-api",
            "29",
            "--lib",
            android_jar.to_str().unwrap(),
            "--output",
            seed_dex.to_str().unwrap(),
            classes_jar.to_str().unwrap(),
            kotlin_stdlib.to_str().unwrap(),
        ])
        .output()
        .expect("run d8 on seeded classes");
    assert!(
        d8_out.status.success(),
        "d8 failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&d8_out.stdout),
        String::from_utf8_lossy(&d8_out.stderr)
    );

    let unsigned = seed_work.join("unsigned.apk");
    fs::copy(unseeded_apk, &unsigned).expect("copy unseeded APK");
    let _ = Command::new("zip")
        .args(["-q", "-d", unsigned.to_str().unwrap(), "classes*.dex"])
        .output();
    let dex_files: Vec<String> = fs::read_dir(&seed_dex)
        .expect("read seed dex dir")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name.starts_with("classes") && name.ends_with(".dex")).then_some(name)
        })
        .collect();
    assert!(!dex_files.is_empty(), "d8 produced no classes*.dex");
    let mut zadd = Command::new("zip");
    zadd.current_dir(&seed_dex)
        .args(["-q", "-0", "-u", unsigned.to_str().unwrap()]);
    for d in &dex_files {
        zadd.arg(d);
    }
    let zadd_out = zadd.output().expect("update APK with seeded dex");
    assert!(zadd_out.status.success(), "zip -u seeded dex failed");

    let aligned = seed_work.join("aligned.apk");
    let align_out = Command::new(build_tools.join("zipalign"))
        .args([
            "-f",
            "-P",
            "16",
            "4",
            unsigned.to_str().unwrap(),
            aligned.to_str().unwrap(),
        ])
        .output()
        .expect("zipalign seeded APK");
    assert!(align_out.status.success(), "zipalign seeded APK failed");

    let keystore = root.join("target/android/debug.keystore");
    let sign_out = Command::new(build_tools.join("apksigner"))
        .args([
            "sign",
            "--v1-signing-enabled",
            "false",
            "--ks",
            keystore.to_str().unwrap(),
            "--ks-pass",
            "pass:android",
            "--ks-key-alias",
            "exact",
            "--key-pass",
            "pass:android",
            "--out",
            out_apk.to_str().unwrap(),
            aligned.to_str().unwrap(),
        ])
        .output()
        .expect("apksigner seeded APK");
    assert!(
        sign_out.status.success(),
        "apksigner seeded APK failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&sign_out.stdout),
        String::from_utf8_lossy(&sign_out.stderr)
    );
}
