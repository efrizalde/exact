//! Seeded defect witness for `real-ime-composition-android` (`LLP 1207` D7):
//! builds a real Android hybrid ARM64 APK (`org.exact.imeprobe`), installs and launches it on an
//! attached Android emulator, focuses the native `ExactEditText` with the platform IME bound,
//! drives real text entry, backspace editing, `KEYCODE_ENTER` submit, and authoritative engine
//! reset observed outside-process via `uiautomator dump`, and verifies Android E9 composition
//! reconciliation against seeded marked-text overwrite, repeated-commit, and delayed-echo faults.

mod wire;

use exact_android::fields::FieldReconcileState;
use exact_android::{FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, Viewport};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const PKG: &str = "org.exact.imeprobe";
const DUMP_PATH: &str = "/sdcard/exact-ime-probe.xml";
const SEED_NAME: &str = "android-ime-composition";

const IME_PROBE_APP: &str = r##"
component App:
  state shown = false
  state query = ""
  state draft = ""
  state edits = 0
  state submitted = ""
  state submits = 0
  action toggle:
    shown = !shown
  action edit(value: string):
    query = value
  action onEdit(v: string):
    draft = v
    edits = edits + 1
  action onSubmit:
    submitted = draft
    submits = submits + 1
  action preset:
    draft = "server-reset"
  view:
    column width="100%" height="100%" background-color="#f8fafc" padding=24 gap=16:
      text "IME Probe" role="heading" aria-level=1 font-size=22 testId="ime-hdr"
      button "Toggle field" press=toggle testId="toggle"
      if shown:
        input value=query input=edit autofocus=true placeholder="Search" aria-label="Search" testId="search" height=48
      input value=draft input=onEdit submit=onSubmit autocapitalize="none" placeholder="Compose" aria-label="Compose field" width=(draft == "server-reset" ? 168 : 224) height=56 background-color="#ffffff" testId="ime-field"
      button press=preset width=240 height=56 background-color="#e2e8f0" testId="btn-preset":
        text "Server Reset"
      text `State | v=${draft} | n=${edits} | sub=${submitted} | sn=${submits}` font-size=16 testId="ime-state"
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
    // Field geometry rounds each dimension to pixels independently.
    fn has_field_width(&self, heights: i32) -> bool {
        let (left, top, right, bottom) = self.bounds;
        let height = bottom - top;
        let error = (right - left - heights * height).abs();
        height > 0 && error <= (heights + 1) / 2
    }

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
        ok && out.contains("UI hierchary dumped") || out.contains("dumped to"),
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
        thread::sleep(Duration::from_millis(250));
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

#[derive(Clone, Copy)]
enum CompositionSeed {
    None,
    OverwriteMarkedText,
    RepeatCompositionCommit,
    DelayedEchoOverwrite,
}

fn ime_probe() -> Result<(Session, wire::Mirror), String> {
    let plan = contract::compile(IME_PROBE_APP)
        .map_err(|e| format!("compile IME probe: {e:?}"))?
        .encode();
    let mut session = Session::boot(
        &plan,
        1,
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .map_err(|e| format!("boot session: {e}"))?;
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    Ok((session, scene))
}

#[test]
fn autofocus_reaches_android_on_both_mounts_without_setting_checked() -> Result<(), String> {
    let (mut session, mut scene) = ime_probe()?;
    let mut mounts = Vec::new();
    for now in 1..=3 {
        let toggle = scene.by_test_id("toggle").unwrap();
        assert!(session.press(scene.revision, toggle, scene.nodes[&toggle].generation, now));
        scene.apply(&session.take_and_acknowledge_delta().unwrap());
        assert!(!scene.nodes[&scene.by_test_id("ime-field").unwrap()].autofocus);
        if now == 2 {
            assert!(scene.by_test_id("search").is_none());
            continue;
        }
        let id = scene.by_test_id("search").unwrap();
        let flags = session.snapshot().item(id).unwrap().node.flags;
        assert_ne!(flags & exact_scene::flag::AUTOFOCUS, 0);
        assert_eq!(scene.nodes[&id].flags & exact_android::FLAG_AX_CHECKED, 0);
        mounts.push(scene.nodes[&id].autofocus);
    }
    assert_eq!(mounts, [true, true]);
    Ok(())
}

#[test]
fn field_width_follows_the_published_reset() -> Result<(), String> {
    let (mut session, mut scene) = ime_probe()?;
    let field = scene.by_test_id("ime-field").unwrap();
    let generation = scene.nodes[&field].generation;
    let preset = scene.by_test_id("btn-preset").unwrap();
    assert_eq!(scene.nodes[&field].frame[2..], [224., 56.]);
    assert!(session.text(scene.revision, field, generation, "hello".into(), 10));
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(scene.nodes[&field].text, "hello");
    assert_eq!(scene.nodes[&field].frame[2..], [224., 56.]);
    assert!(session.press(scene.revision, preset, scene.nodes[&preset].generation, 20));
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(scene.nodes[&field].generation, generation);
    assert_eq!(scene.nodes[&field].text, "server-reset");
    assert_eq!(scene.nodes[&field].frame[2..], [168., 56.]);
    Ok(())
}

fn run_e9_composition_journey(seed: CompositionSeed) -> Result<(), String> {
    // 1. Active IME composition holds concurrent engine text updates instead of clobbering
    //    marked text (mirroring `ExactFieldHost.kt` `reconcileEngineText`).
    let mut state = FieldReconcileState::default();
    state.composing = true;
    state.live_text = "nihon".to_owned();

    let overwrote_during_comp = match seed {
        CompositionSeed::OverwriteMarkedText => {
            // Seeded fault: apply engine text without checking `isComposing`.
            state.live_text = "server-reset".to_owned();
            true
        }
        _ => state.on_engine_text("server-reset"),
    };
    if overwrote_during_comp || state.live_text != "nihon" {
        return Err(format!(
            "marked text overwritten during active IME composition: live_text={:?}",
            state.live_text
        ));
    }
    if state.pending_engine_text.as_deref() != Some("server-reset") {
        return Err("engine text during active composition was dropped instead of held".to_owned());
    }

    // 2. Composition commit (`commitText("日本")` + `finishComposingText()`):
    //    `onCompositionChanged` and `afterTextChanged` both observe `"日本"` after composing ends;
    //    only ONE edit may be dispatched (`edits == 1`, never repeated).
    state.composing = false;
    let first_dispatch = state.on_user_type("日本");
    let second_dispatch = match seed {
        CompositionSeed::RepeatCompositionCommit => true,
        _ => state.on_user_type("日本"),
    };
    let mut delivered_edits = 0u32;
    if first_dispatch {
        delivered_edits += 1;
    }
    if second_dispatch {
        delivered_edits += 1;
    }
    if delivered_edits != 1 {
        return Err(format!(
            "composition end repeated committed text: delivered_edits={delivered_edits}"
        ));
    }
    let _ = state.on_post_complete(false);

    // 3. Delayed echo of an older intermediate edit `"日"` while user already committed `"日本"`
    //    must NOT overwrite newer text while `pending_text_posts > 0`.
    let mut echo = FieldReconcileState::default();
    assert!(echo.on_user_type("日"));
    assert!(echo.on_user_type("日本"));
    let reverted = match seed {
        CompositionSeed::DelayedEchoOverwrite => {
            echo.live_text = "日".to_owned();
            true
        }
        _ => echo.on_engine_text("日"),
    };
    if reverted || echo.live_text != "日本" {
        return Err(format!(
            "delayed echo overwrote newer IME text: live_text={:?}",
            echo.live_text
        ));
    }
    let _ = echo.on_post_complete(true);
    let _ = echo.on_engine_text("日本");
    let _ = echo.on_post_complete(false);
    if echo.live_text != "日本" {
        return Err(format!(
            "reconciled text diverged after echo settle: {:?}",
            echo.live_text
        ));
    }

    // 4. Composition cancellation (`finishComposingText()` back to original text): releases held
    //    authoritative clear `""` cleanly without leaving stale marked text behind.
    let mut cancel = FieldReconcileState {
        live_text: "draft".to_owned(),
        last_dispatched_text: "draft".to_owned(),
        last_applied_engine_text: "draft".to_owned(),
        composing: true,
        ..Default::default()
    };
    if cancel.on_engine_text("") || cancel.live_text != "draft" {
        return Err("marked text lost before composition cancellation".to_owned());
    }
    if !cancel.on_composition_ended() || !cancel.live_text.is_empty() {
        return Err(format!(
            "held authoritative clear did not release on composition end: {:?}",
            cancel.live_text
        ));
    }

    Ok(())
}

fn check_field_host_ime_contracts(root: &Path) {
    let host = fs::read_to_string(
        root.join("android/hybrid/app/src/main/java/exact/android/ExactFieldHost.kt"),
    )
    .expect("read ExactFieldHost.kt");
    for needle in [
        "InputConnectionWrapper",
        "override fun setComposingText(",
        "override fun commitText(",
        "override fun finishComposingText(",
        "BaseInputConnection.getComposingSpanStart",
        "!isComposing(binding.view)",
        "maybeReleaseHeldEngineText(binding)",
        "edit.clearComposingText()",
    ] {
        assert!(
            host.contains(needle),
            "ExactFieldHost.kt missing required IME composition guard `{needle}`"
        );
    }
}

#[test]
#[ignore = "builds and drives an Android hybrid APK with the live Android IME on an attached Android emulator"]
fn android_real_ime_composition_and_seeded_regressions() {
    let root = repo_root();
    check_field_host_ime_contracts(&root);

    let serial = pick_available_device();

    // 1. Build a real ARM64 release APK for `IME_PROBE_APP` outside the repository tree.
    let stage = TempStage::new("exact-android-ime-probe");
    let app_dir = stage.path().join("ime-probe-app");
    fs::create_dir_all(&app_dir).expect("create probe app dir");
    fs::write(
        app_dir.join("app.json"),
        format!(
            "{{\n  \"app\": {{\n    \"id\": \"{PKG}\",\n    \"name\": \"IME Probe\"\n  }}\n}}\n"
        ),
    )
    .expect("write app.json");
    // Only the APK selects the field command reader. The wire probes also run without it.
    let app = IME_PROBE_APP
        .replace(
            "  action toggle:",
            r#"  action mountBlur:
    shown = true
    blur()
  action openEditor:
    showModal("editor")
    focus("query")
  action dismissKeyboard:
    blur()
  action done:
    close("editor")
    focus("compose")
  action toggle:"#,
        )
        .replace("input value=draft", "input id=\"compose\" value=draft")
        + r#"      button "Mount and blur" press=mountBlur testId="mount-blur"
      button "Open editor" press=openEditor testId="open-editor"
      dialog id="editor" closedby="any" width=320 height=200:
        column:
          input id="query" aria-label="Query" testId="query" height=48
          button "Hide keyboard" press=dismissKeyboard testId="hide-keyboard"
          button "Done" press=done testId="done"
"#;
    fs::write(app_dir.join("app.contract"), app).expect("write app.contract");

    let apk = stage.path().join("ime-probe-app.apk");
    let build_out = Command::new(root.join("android/hybrid/build.sh"))
        .current_dir(&root)
        .arg(&app_dir)
        .args(["--out", apk.to_str().unwrap(), "--profile", "release"])
        .output()
        .expect("run android/hybrid/build.sh");
    assert!(
        build_out.status.success(),
        "android/hybrid/build.sh failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build_out.stdout),
        String::from_utf8_lossy(&build_out.stderr),
    );
    assert!(apk.is_file(), "expected built APK at {}", apk.display());

    // 2. Install and launch on the live Android emulator.
    let _ = adb(&serial, &["shell", "am", "force-stop", PKG]);
    let (ok, out, err) = adb(&serial, &["install", "-r", apk.to_str().unwrap()]);
    assert!(ok, "adb install failed on {serial}: {out} {err}");
    let _installed = InstalledApk {
        serial: serial.clone(),
        pkg: PKG.to_owned(),
    };

    let (ok, out, err) = adb(
        &serial,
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

    // 3. Wait for initial outside-process hierarchy with real native EditText.
    let initial = wait_for_tree(&serial, Duration::from_secs(15), |nodes| {
        find_by_id(nodes, "ime-field").is_some_and(|n| n.has_field_width(4))
            && find_by_id(nodes, "ime-state")
                .is_some_and(|n| n.text == "State | v= | n=0 | sub= | sn=0")
    })
    .unwrap_or_else(|last| {
        panic!("timed out waiting for initial IME probe tree on {serial}: {last:#?}")
    });

    let (x, y) = find_by_id(&initial, "mount-blur").unwrap().center();
    tap(&serial, x, y);
    let blurred = wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "search").is_some()
    })
    .expect("Search should mount in the turn that blurs the surface");
    assert!(
        !find_by_id(&blurred, "search").unwrap().focused,
        "queued autofocus overrode blur on the new editor"
    );
    let (x, y) = find_by_id(&blurred, "toggle").unwrap().center();
    tap(&serial, x, y);
    let mut tree = wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "search").is_none() && find_by_id(nodes, "ime-field").is_some()
    })
    .expect("the blurred Search should unmount");
    for expected in ["7", "77"] {
        let (x, y) = find_by_id(&tree, "toggle").unwrap().center();
        tap(&serial, x, y);
        wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
            find_by_id(nodes, "search").is_some_and(|n| n.focused)
                && adb(&serial, &["shell", "dumpsys", "input_method"])
                    .1
                    .contains("mInputShown=true")
        })
        .expect("Search should gain focus and show the keyboard without a tap");
        let (ok, out, err) = adb(&serial, &["shell", "input", "text", "7"]);
        assert!(ok, "adb input text failed: {out} {err}");
        let shown = wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
            find_by_id(nodes, "search").is_some_and(|n| n.text == expected && n.focused)
        })
        .expect("the newly mounted Search field should receive typing");
        let (x, y) = find_by_id(&shown, "toggle").unwrap().center();
        tap(&serial, x, y);
        tree = wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
            find_by_id(nodes, "search").is_none() && find_by_id(nodes, "ime-field").is_some()
        })
        .expect("Search should unmount");
    }

    // A command may arrive before the opening or uncovered window has input focus.
    for (button, editor, focused) in [
        ("open-editor", "query", true),
        ("hide-keyboard", "query", false),
        ("done", "ime-field", true),
    ] {
        let (x, y) = find_by_id(&tree, button)
            .expect("missing dialog action")
            .center();
        tap(&serial, x, y);
        tree = wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
            find_by_id(nodes, editor).is_some_and(|n| n.focused == focused)
                && adb(&serial, &["shell", "dumpsys", "input_method"])
                    .1
                    .contains(if focused {
                        "mInputShown=true"
                    } else {
                        "mInputShown=false"
                    })
        })
        .unwrap_or_else(|last| panic!("focus and keyboard after {button}: {last:#?}"));
    }

    let field = find_by_id(&tree, "ime-field").expect("ime-field EditText");
    assert_eq!(
        field.class, "android.widget.EditText",
        "native editable input must mount a real android.widget.EditText"
    );

    // 4. Tap the native EditText and confirm the Android platform IME binds to ExactEditText.
    let (fx, fy) = field.center();
    tap(&serial, fx, fy);
    let focused_tree = wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "ime-field").is_some_and(|n| n.focused)
    })
    .unwrap_or_else(|last| {
        panic!("ime-field failed to acquire focus after tap on {serial}: {last:#?}")
    });
    assert!(
        find_by_id(&focused_tree, "ime-field").is_some_and(|n| n.focused),
        "ime-field must be focused"
    );

    let (ok, ime_dump, _) = adb(&serial, &["shell", "dumpsys", "input_method"]);
    assert!(
        ok && ime_dump.contains(PKG) && ime_dump.contains("ExactEditText"),
        "platform IME did not bind to {PKG}'s ExactEditText in dumpsys input_method"
    );

    // 5. Type real text into the focused native EditText, backspace one character, append a
    //    replacement character, and submit with KEYCODE_ENTER.
    let (ok, out, err) = adb(&serial, &["shell", "input", "text", "hello"]);
    assert!(ok, "adb input text failed: {out} {err}");

    let after_hello = wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "ime-field").is_some_and(|n| n.text == "hello" && n.has_field_width(4))
            && find_by_id(nodes, "ime-state")
                .is_some_and(|n| n.text.starts_with("State | v=hello | n="))
    })
    .unwrap_or_else(|last| {
        panic!("hello edit did not reconcile between EditText and engine state: {last:#?}")
    });
    let state_hello = &find_by_id(&after_hello, "ime-state").unwrap().text;
    assert!(
        state_hello.ends_with("| sub= | sn=0"),
        "typing alone must not fire submit early: {state_hello:?}"
    );

    let (ok, out, err) = adb(&serial, &["shell", "input", "keyevent", "67"]);
    assert!(ok, "adb KEYCODE_DEL failed: {out} {err}");
    let (ok, out, err) = adb(&serial, &["shell", "input", "text", "p"]);
    assert!(ok, "adb replacement text failed: {out} {err}");
    let (ok, out, err) = adb(&serial, &["shell", "input", "keyevent", "66"]);
    assert!(ok, "adb KEYCODE_ENTER failed: {out} {err}");

    let after_submit = wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "ime-field").is_some_and(|n| n.text == "hellp")
            && find_by_id(nodes, "ime-state").is_some_and(|n| {
                n.text.contains("v=hellp |") && n.text.ends_with("| sub=hellp | sn=1")
            })
    })
    .unwrap_or_else(|last| {
        panic!("backspace + replacement + Enter submit did not settle cleanly: {last:#?}")
    });

    // 6. Tap Server Reset while the field is focused and verify authoritative engine text syncs
    //    cleanly to the live EditText once no composition or pending edit is in flight.
    let reset_btn = find_by_id(&after_submit, "btn-preset").expect("btn-preset");
    let (rx, ry) = reset_btn.center();
    tap(&serial, rx, ry);

    wait_for_tree(&serial, Duration::from_secs(10), |nodes| {
        find_by_id(nodes, "ime-field")
            .is_some_and(|n| n.text == "server-reset" && n.has_field_width(3))
            && find_by_id(nodes, "ime-state").is_some_and(|n| n.text.contains("v=server-reset |"))
    })
    .unwrap_or_else(|last| {
        panic!(
            "authoritative server-reset did not update and resize the focused EditText: {last:#?}"
        )
    });

    // 7. Verify Android E9 composition reconciliation and refuse all three seeded IME regressions.
    run_e9_composition_journey(CompositionSeed::None)
        .expect("unseeded Android E9 composition journey must pass");

    let overwrite_err = run_e9_composition_journey(CompositionSeed::OverwriteMarkedText)
        .expect_err("seeded marked-text overwrite during composition must be refused");
    assert!(
        overwrite_err.contains("marked text overwritten during active IME composition"),
        "unexpected overwrite error: {overwrite_err}"
    );
    eprintln!("seed refused: android-ime-composition :: {overwrite_err}");

    let repeat_err = run_e9_composition_journey(CompositionSeed::RepeatCompositionCommit)
        .expect_err("seeded repeated composition-end commit must be refused");
    assert!(
        repeat_err.contains("composition end repeated committed text"),
        "unexpected repeat error: {repeat_err}"
    );

    let echo_err = run_e9_composition_journey(CompositionSeed::DelayedEchoOverwrite)
        .expect_err("seeded delayed-echo overwrite must be refused");
    assert!(
        echo_err.contains("delayed echo overwrote newer IME text"),
        "unexpected delayed-echo error: {echo_err}"
    );

    assert_eq!(SEED_NAME, "android-ime-composition");
}
