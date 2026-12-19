//! W1 integration and contract tests for `LLP 1246.000`:
//! - Dynamic `TextInput` `PropId::Type` (`FieldHints.secure` live reveal/conceal at same generation)
//! - Full self-framing `FieldHints` wire projection (including `apps/shop` search-input and placeholder colour)
//! - Captured `ShownInputs::post_shown` coexistence of `text`, `submit`, and gesture `native_event`
//!   across both `Session::boot` and `Session::new_in_app`
//! - `field_edit_queued`, E9 source-contract invariants, and unknown partial node rejection.

mod wire;

#[cfg(exact_native)]
use exact_android::window::AndroidApp;
use exact_android::{FixedMeasure, Session, FLAG_FIELD_BARE};
use exact_engine_api::{SafeAreaInsets, Viewport};
use std::fs;
use std::path::PathBuf;
use wire::Mirror;

fn viewport() -> Viewport {
    Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    }
}

fn compile_plan(source: &str) -> Vec<u8> {
    contract::compile(source)
        .expect("compile contract")
        .encode()
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn hybrid_jni_uses_utf16_new_string_and_get_string_region_for_all_strings() {
    let jni_src = include_str!("../src/jni.rs");
    assert!(
        !jni_src.contains("FN_NEW_STRING_UTF")
            && !jni_src.contains("FN_GET_STRING_UTF_CHARS")
            && !jni_src.contains("FN_RELEASE_STRING_UTF_CHARS")
            && !jni_src.contains("new_string_utf("),
        "android/hybrid/src/jni.rs must use UTF-16 NewString/GetStringRegion instead of NewStringUTF/GetStringUTFChars"
    );
    assert!(jni_src.contains("unsafe fn new_jstring("));
    // Round-trip 4-byte supplementary scalars (emoji, math, CJK Ext B) and embedded NUL through UTF-16.
    for sample in [
        "Hello 🚀 world",
        "Math 𝕳 and CJK 𠀀",
        "with\0nul\0bytes",
        "",
    ] {
        let units: Vec<u16> = sample.encode_utf16().collect();
        assert_eq!(
            exact_android::fields::decode_utf16_strict(&units).as_deref(),
            Some(sample)
        );
    }
}

#[test]
fn unknown_partial_node_without_geom_is_refused_by_wire_mirror() {
    // Craft a minimal incremental delta (whole = 0) with 1 node missing MASK_GEOM (mask = 0x80).
    let mut delta = Vec::new();
    delta.extend_from_slice(&2u64.to_le_bytes()); // revision
    delta.extend_from_slice(&1u32.to_le_bytes()); // generation
    delta.push(0); // whole = false
    delta.extend_from_slice(&0u32.to_le_bytes()); // roots
    delta.extend_from_slice(&0u32.to_le_bytes()); // removed
    delta.extend_from_slice(&0u32.to_le_bytes()); // renewed
    delta.extend_from_slice(&1u32.to_le_bytes()); // node count = 1
    delta.extend_from_slice(&999u32.to_le_bytes()); // unknown node id
    delta.push(1 << 7); // MASK_META_STR without MASK_GEOM

    let mut mirror = Mirror::default();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        mirror.apply(&delta);
    }));
    assert!(
        result.is_err(),
        "unknown partial node without MASK_GEOM must fail closed"
    );
}

#[test]
fn android_field_host_source_contracts_and_line_caps_hold() {
    let root = repo();
    let activity = fs::read_to_string(
        root.join("android/hybrid/app/src/main/java/exact/android/ExactActivity.kt"),
    )
    .unwrap();
    let host = fs::read_to_string(
        root.join("android/hybrid/app/src/main/java/exact/android/ExactFieldHost.kt"),
    )
    .unwrap();
    let scene =
        fs::read_to_string(root.join("android/hybrid/app/src/main/java/exact/android/Scene.kt"))
            .unwrap();
    let native_kt =
        fs::read_to_string(root.join("android/hybrid/app/src/main/java/exact/android/Native.kt"))
            .unwrap();
    let hybrid_lib = fs::read_to_string(root.join("android/hybrid/src/lib.rs")).unwrap();
    let jni_rs = fs::read_to_string(root.join("android/hybrid/src/jni.rs")).unwrap();

    assert!(
        activity.lines().count() < 1500,
        "ExactActivity.kt exceeds 1500 lines"
    );
    assert!(
        hybrid_lib.lines().count() < 1500,
        "android/hybrid/src/lib.rs exceeds 1500 lines"
    );

    // Scene.kt skips KIND_FIELD in descendantText (password accessibility privacy) and rejects unknown partial nodes.
    assert!(scene.contains("if (node.kind == KIND_FIELD || node.isEditable) return"));
    assert!(scene.contains("check(!isNew || (mask and MASK_GEOM) != 0)"));
    assert!(scene.contains("FLAG_FIELD_SUBMIT = 1 shl 16"));
    assert!(scene.contains("FLAG_FIELD_BARE = 1 shl 17"));
    assert!(scene.contains("FLAG_FIELD_READONLY = 1 shl 9"));

    // Native.kt carries UI-captured secure flag, submit, and fieldEditQueued.
    assert!(native_kt.contains("fun text(handle: Long, revision: Long, node: Int, generation: Int, value: String, secure: Boolean, nowMs: Long): Boolean"));
    assert!(native_kt.contains("fun submit(handle: Long, revision: Long, node: Int, generation: Int, nowMs: Long): Boolean"));
    assert!(native_kt.contains(
        "fun fieldEditQueued(handle: Long, revision: Long, node: Int, generation: Int): Boolean"
    ));

    // ExactFieldHost.kt implements direct InputConnection composition tracking, try/finally watch suppression,
    // FIELDREADONLY/isEnabled, single-fire Enter, and UI-thread secure capture.
    for needle in [
        "InputConnectionWrapper",
        "if (edit.isFocused)",
        "hideSoftInputFromWindow(edit.windowToken, 0)",
        "override fun finishComposingText()",
        "BaseInputConnection.getComposingSpanStart",
        "val value = edit.text ?: \"\"",
        "!android.text.TextUtils.equals(value, binding.lastDispatchedText)",
        "dispatchLiveTextEdit(id, binding, target, value.toString())",
        "binding.suppressWatch = true",
        "binding.suppressWatch = false",
        "val secureAtCapture = binding.isSecure",
        "edit.isEnabled = !disabled",
        "node.isReadonlyField",
        "EditorInfo.IME_NULL",
        "EditorInfo.IME_ACTION_UNSPECIFIED",
        "PLACEHOLDER_COLOURED_BIT",
        "resolveFieldBackground(",
        "node.isFieldBare",
    ] {
        assert!(
            host.contains(needle),
            "ExactFieldHost.kt missing `{needle}`"
        );
    }

    let watcher = host
        .split_once("override fun afterTextChanged(")
        .unwrap()
        .1
        .split_once("edit.setOnEditorActionListener")
        .unwrap()
        .0;
    assert!(!watcher.contains("s?.toString()"));
    assert!(watcher.contains("android.text.TextUtils.equals(value, binding.changeDraftOriginal)"));
    assert!(watcher.contains("if (composing) return"));
    assert!(watcher.contains("android.text.TextUtils.equals(value, binding.lastDispatchedText)"));
    assert!(watcher.contains("dispatchLiveTextEdit(id, binding, target, value.toString())"));

    let retire = host.split_once("private fun retireExcept(").unwrap().1;
    let clear = retire
        .find(r#"setEditTextSafely(binding, "", preserveCursor = false)"#)
        .unwrap();
    let before_clear = &retire[..clear];
    assert!(before_clear.contains("edit.autofocusOnWindowFocus = null"));
    assert!(before_clear.contains("edit.onCompositionChanged = null"));
    assert!(before_clear.contains("scene.nodes[id]?.generation == binding.generation"));
    assert!(before_clear.contains("flushChangeDraft(id, binding)"));
    assert!(before_clear.contains(r#"recordEngineText(binding, "")"#));

    // ExactActivity syncs native fields whenever live editable nodes exist so ancestor shifts / overlays update EditText.
    assert!(
        activity.contains("if (scene.editableChanged || scene.editableIds.isNotEmpty())"),
        "ExactActivity.kt must sync native fields whenever editableIds is non-empty"
    );

    // JNI uses verified NDK table indices (163 NewString, 164 GetStringLength, 220 GetStringRegion), never 172 for string region.
    assert!(jni_rs.contains("const FN_NEW_STRING: usize = 163;"));
    assert!(jni_rs.contains("const FN_GET_STRING_LENGTH: usize = 164;"));
    assert!(jni_rs.contains("const FN_GET_STRING_REGION: usize = 220;"));
    assert!(jni_rs.contains("const FN_NEW_OBJECT_ARRAY: usize = 172;"));
}

#[cfg(exact_native)]
#[test]
fn textarea_insets_follow_layout_even_when_the_frame_stays_fixed() {
    let plan = compile_plan(
        r##"
component App:
  state stage = 0
  action advance:
    stage = stage + 1
  view:
    column:
      button "Next" press=advance testId="next"
      textarea rows=1 font-size=14 aria-label="Plain" testId="plain"
      textarea rows=1 font-size=14 padding=8 aria-label="Padded" testId="padded"
      textarea rows=1 font-size=14 height=36 width=200 box-sizing="border-box" aria-label="Fixed" testId="fixed"
        border-style="solid" border-color="#123456" border-width=(stage == 1 ? 1 : 0)
        padding-top=(stage == 0 ? 8 : stage == 1 ? 2 : 0)
        padding-right=(stage == 0 ? 8 : stage == 1 ? 6 : 0)
        padding-bottom=(stage == 0 ? 8 : stage == 1 ? 4 : 0)
        padding-left=(stage == 0 ? 8 : stage == 1 ? 18 : 0)
"##,
    );
    let mut session = Session::boot(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut scene = Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let plain = &scene.nodes[&scene.by_test_id("plain").unwrap()];
    let padded = &scene.nodes[&scene.by_test_id("padded").unwrap()];
    assert_eq!(plain.field_insets, [0.; 4]);
    assert_eq!(padded.field_insets, [8.; 4]);
    assert_eq!(padded.frame[3] - 16., plain.frame[3]);

    let fixed = scene.by_test_id("fixed").unwrap();
    let next = scene.by_test_id("next").unwrap();
    let frame = scene.nodes[&fixed].frame;
    assert_eq!(scene.nodes[&fixed].field_insets, [8.; 4]);
    for (time, edges) in [(1, [3., 7., 5., 19.]), (2, [0.; 4])] {
        assert!(session.press(scene.revision, next, scene.nodes[&next].generation, time));
        let delta = scene.apply(&session.take_and_acknowledge_delta().unwrap());
        assert!(!delta.whole);
        assert_eq!(scene.nodes[&fixed].frame, frame);
        assert_eq!(scene.nodes[&fixed].field_insets, edges);
    }
}

#[cfg(exact_native)]
#[test]
fn dynamic_password_type_updates_field_hints_in_place_and_preserves_generation() {
    let src = r##"
component App:
  state revealed = false
  state secret = ""
  action toggle:
    revealed = !revealed
  action typed(v: string):
    secret = v
  view:
    column width="100%" height="100%":
      button "Toggle" press=toggle testId="toggle"
      input type=(revealed ? "text" : "password")
        value=secret
        input=typed
        placeholder="Secret"
        aria-label="Secret"
        testId="pw"
"##;
    let plan = compile_plan(src);
    let mut session = Session::boot(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));

    let pw_id = mirror.by_test_id("pw").expect("password field mounted");
    let gen0 = mirror.nodes[&pw_id].generation;
    let hints0 = mirror.nodes[&pw_id]
        .field_hints
        .expect("FieldHints present under exact_native");
    assert!(
        hints0.secure,
        "initial revealed=false must publish secure=true"
    );
    assert_eq!(hints0.keyboard, 0, "password uses text keyboard");
    assert_eq!(hints0.capitalization, 0, "password disables capitalization");
    assert_eq!(hints0.content, 11, "password defaults to current-password");
    assert!(hints0.correction_off, "password disables autocorrection");

    // Capture a masked edit with explicit UI-captured secure=true even if Reveal runs first.
    let toggle_id = mirror.by_test_id("toggle").expect("toggle button");
    let toggle_gen = mirror.nodes[&toggle_id].generation;
    assert!(session.press(mirror.revision, toggle_id, toggle_gen, 10));
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("delta after reveal"),
    );

    let pw_after = mirror.by_test_id("pw").expect("field stays mounted");
    assert_eq!(pw_after, pw_id, "Reveal preserves field node ID");
    assert_eq!(
        mirror.nodes[&pw_after].generation, gen0,
        "Reveal preserves field generation without remount"
    );
    let hints1 = mirror.nodes[&pw_after]
        .field_hints
        .expect("FieldHints after reveal");
    assert!(!hints1.secure, "revealed=true must publish secure=false");
    assert_eq!(hints1.capitalization, 1, "text defaults to sentences");

    // Toggle back to concealed password.
    assert!(session.press(mirror.revision, toggle_id, toggle_gen, 20));
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("delta after conceal"),
    );
    let hints2 = mirror.nodes[&pw_id]
        .field_hints
        .expect("FieldHints after conceal");
    assert!(hints2.secure, "concealed again must publish secure=true");

    // Passing capture-time secure=true through text_with_capture succeeds and drains cleanly.
    assert!(session.text_with_capture(mirror.revision, pw_id, gen0, "hunter2".into(), true, 30));
    assert!(!session.field_edit_queued(mirror.revision, pw_id, gen0));
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("delta after text"),
    );
    assert_eq!(mirror.nodes[&pw_id].text, "hunter2");
}

#[cfg(exact_native)]
#[test]
fn field_hints_wire_projects_traits_placeholder_colour_and_refuses_seeded_drop() {
    let src = r##"
component App
  state q = ""
  state code = ""
  action editQ(v: string)
    q = v
  action editCode(v: string)
    code = v
  view
    column width="100%" height="100%"
      input type="search" value=q input=editQ placeholder="Search products" aria-label="Search" testId="search" enterkeyhint="search" autocapitalize="none" autocomplete="off"
      input type="text" inputmode="decimal" enterkeyhint="send" autocapitalize="words" autocomplete="email" value=code input=editCode placeholder="Amount" aria-label="Amount" testId="amount"
"##;
    let plan = compile_plan(src);
    let mut session = Session::boot(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));

    let search = mirror.by_test_id("search").expect("search field");
    let sh = mirror.nodes[&search].field_hints.expect("search hints");
    assert_eq!(mirror.nodes[&search].placeholder, "Search products");
    assert_eq!(sh.keyboard, 7, "type=search -> keyboard 7");
    assert_eq!(sh.returnkey, 4, "enterkeyhint=search -> returnkey 4");
    assert_eq!(sh.capitalization, 0, "autocapitalize=none -> 0");
    assert_eq!(sh.content, 0, "autocomplete=off -> content 0");
    assert!(sh.correction_off, "autocomplete=off -> correction_off");
    assert!(sh.spelling_off, "autocomplete=off -> spelling_off");
    assert!(!sh.secure);

    let amount = mirror.by_test_id("amount").expect("amount field");
    let ah = mirror.nodes[&amount].field_hints.expect("amount hints");
    assert_eq!(ah.keyboard, 3, "inputmode=decimal -> keyboard 3");
    assert_eq!(ah.returnkey, 5, "enterkeyhint=send -> returnkey 5");
    assert_eq!(ah.capitalization, 2, "autocapitalize=words -> 2");
    assert_eq!(ah.content, 37, "autocomplete=email -> content 37");

    // W1 seeded failure: dropping FieldHints at the encoder emits presence tag 0 and omits traits.
    let mut dropped = Vec::new();
    exact_android::fields::encode_field_hints(
        &mut dropped,
        session.snapshot(),
        search,
        false,
        true,
        None,
    );
    assert_eq!(
        dropped,
        vec![0],
        "seeded drop must emit tag 0 with no trait words"
    );
    let mut kept = Vec::new();
    exact_android::fields::encode_field_hints(
        &mut kept,
        session.snapshot(),
        search,
        false,
        false,
        None,
    );
    assert_eq!(
        kept.len(),
        9,
        "present FieldHints emits tag 1 + 2 u32 words"
    );
    assert_eq!(kept[0], 1);
}

#[cfg(exact_native)]
#[test]
fn captured_submit_and_gestures_coexist_on_boot_and_in_app_and_refuse_bad_targets() {
    let src = r##"
component App
  state draft = ""
  state submitted = ""
  state swiped = 0
  state locked = false
  action edit(v: string)
    draft = v
  action save
    submitted = draft
  action onSwipe
    swiped = swiped + 1
  action lock
    locked = true
  view
    column width="100%" height="100%"
      view gesture="swipe" swiperight=onSwipe testId="card" width="100%" height=60
        text `Swiped ${swiped}` testId="swiped-count"
      input value=draft input=edit submit=save disabled=locked aria-label="Item" testId="field"
      input value=draft input=edit aria-label="Plain" testId="plain-field"
      button "Lock" press=lock testId="lock-btn"
      text `Saved:${submitted}` testId="saved"
"##;
    let plan = compile_plan(src);

    // Verify on BOTH Session::boot and Session::new_in_app.
    let run_case = |mut session: Session| {
        let mut mirror = Mirror::default();
        mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));

        let field = mirror.by_test_id("field").expect("submit field");
        let plain = mirror.by_test_id("plain-field").expect("plain field");
        let card = mirror.by_test_id("card").expect("gesture card");
        let lock_btn = mirror.by_test_id("lock-btn").expect("lock button");

        assert_ne!(
            mirror.nodes[&field].flags & (1 << 16),
            0,
            "submit field carries flag::FIELDSUBMIT"
        );
        assert_eq!(
            mirror.nodes[&plain].flags & (1 << 16),
            0,
            "plain field without submit= omits flag::FIELDSUBMIT"
        );

        let rev = mirror.revision;
        let fgen = mirror.nodes[&field].generation;
        let pgen = mirror.nodes[&plain].generation;
        let cgen = mirror.nodes[&card].generation;

        // 1. Non-submit field, ahead revision, and stale generation are refused fail-closed.
        assert!(!session.submit(rev, plain, pgen, 1));
        assert!(!session.submit(rev + 99, field, fgen, 2));
        assert!(!session.submit(rev, field, fgen.wrapping_add(1), 3));

        // 2. Typing + submitting delivers the updated draft to the submit handler.
        assert!(session.text_with_capture(rev, field, fgen, "jacket".into(), false, 4));
        assert!(!session.field_edit_queued(rev, field, fgen));
        mirror.apply(
            &session
                .take_and_acknowledge_delta()
                .expect("delta after text"),
        );

        let rev_after_text = mirror.revision;
        assert!(session.submit(rev_after_text, field, fgen, 5));
        mirror.apply(
            &session
                .take_and_acknowledge_delta()
                .expect("delta after submit"),
        );
        let saved = mirror.by_test_id("saved").expect("saved label");
        assert_eq!(mirror.nodes[&saved].text, "Saved:jacket");

        // 3. Gesture commit via native_event still succeeds in the SAME captured session (no WrongSession!).
        let rev_before_swipe = mirror.revision;
        assert!(
            session.native_event(
                rev_before_swipe,
                card,
                cgen,
                exact_scene::NativeEvent::SwipeRight as u32,
                String::new(),
                6,
            ),
            "gesture native_event must coexist with captured submit"
        );
        mirror.apply(
            &session
                .take_and_acknowledge_delta()
                .expect("delta after swipe"),
        );
        let swiped = mirror.by_test_id("swiped-count").expect("swiped count");
        assert_eq!(mirror.nodes[&swiped].text, "Swiped 1");

        // 4. Disabling the field causes submit to be refused without running `save`.
        let lgen = mirror.nodes[&lock_btn].generation;
        assert!(session.press(mirror.revision, lock_btn, lgen, 7));
        mirror.apply(
            &session
                .take_and_acknowledge_delta()
                .expect("delta after lock"),
        );
        assert!(!session.submit(mirror.revision, field, fgen, 8));
    };

    let s1 = Session::boot(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    run_case(s1);

    let app = AndroidApp::from_bytes(&plan).unwrap();
    let s2 = Session::new_in_app(
        &app,
        2,
        true,
        false,
        "/",
        None,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
        || {},
    )
    .unwrap();
    run_case(s2);
}

#[cfg(all(exact_native, exact_canvas_images, exact_dynamic_colours))]
#[test]
fn shop_search_input_projects_exact_field_hints_over_android_wire() {
    let shop_path = repo().join("apps/shop/app.contract");
    let plan = contract::compile_path(&shop_path)
        .expect("compile apps/shop")
        .encode();
    let mut session = Session::boot(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("shop boot delta"),
    );

    // Navigate to Search tab via the search tab control if search-input is not on Home.
    if mirror.by_test_id("search-input").is_none() {
        let search_tab = mirror
            .by_test_id("tab-search")
            .expect("shop search tab control");
        let tab_gen = mirror.nodes[&search_tab].generation;
        assert!(session.press(mirror.revision, search_tab, tab_gen, 10));
        if let Some(d) = session.take_and_acknowledge_delta() {
            mirror.apply(&d);
        }
    }
    let search_id = mirror
        .by_test_id("search-input")
        .expect("apps/shop search-input reachable");
    let hints = mirror.nodes[&search_id]
        .field_hints
        .expect("apps/shop search-input carries FieldHints");
    assert_eq!(mirror.nodes[&search_id].placeholder, "Search products");
    assert_eq!(hints.keyboard, 7, "apps/shop search-input keyboard=search");
    assert_eq!(
        hints.returnkey, 4,
        "apps/shop search-input enterkeyhint=search"
    );
    assert_eq!(
        hints.capitalization, 0,
        "apps/shop search-input autocapitalize=none"
    );
    assert!(
        hints.correction_off,
        "apps/shop search-input autocomplete=off"
    );
    assert!(
        hints.spelling_off,
        "apps/shop search-input autocomplete=off"
    );
    assert!(!hints.secure);
}

#[test]
fn bare_and_transparent_fields_keep_transparent_background_while_default_fields_keep_surface_fill()
{
    let src = r##"
component App:
  state clear = false
  action toggle:
    clear = !clear
  view:
    column width="100%" height="100%" background-color="#F8CF68":
      button "Toggle" press=toggle testId="toggle"
      input placeholder="Default" aria-label="Default" testId="plain"
      input background-color="transparent" placeholder="Trans" aria-label="Trans" testId="trans"
      input appearance="none" background-color="transparent" placeholder="BareTrans" aria-label="BareTrans" testId="bare-trans"
      input background-color="rgba(255,255,255,0)" placeholder="Rgba" aria-label="Rgba" testId="rgba"
      input background-color="rgba(255,255,255,0)" border="1px solid #cbd5e1" placeholder="RgbaBorder" aria-label="RgbaBorder" testId="rgba-border"
      input appearance="none" placeholder="None" aria-label="None" testId="none"
      input background-color="light-dark(transparent, #1e293b)" placeholder="LightDark" aria-label="LightDark" testId="light-dark"
      input background-color=(clear ? "transparent" : "#e0f2fe") placeholder="Dyn" aria-label="Dyn" testId="dyn"
      textarea placeholder="AreaDefault" aria-label="AreaDefault" testId="ta-plain"
      textarea background-color="transparent" placeholder="AreaTrans" aria-label="AreaTrans" testId="ta-trans"
"##;
    let plan = compile_plan(src);
    let mut session = Session::boot(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));

    let id = |name: &str| {
        mirror
            .by_test_id(name)
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    let plain = id("plain");
    let trans = id("trans");
    let bare_trans = id("bare-trans");
    let rgba = id("rgba");
    let rgba_border = id("rgba-border");
    let none = id("none");
    let light_dark = id("light-dark");
    let dyn_field = id("dyn");
    let ta_plain = id("ta-plain");
    let ta_trans = id("ta-trans");
    let toggle = id("toggle");

    // Default fields keep FLAG_FIELD_BARE clear and get the default surface fill.
    for fid in [plain, ta_plain] {
        let node = &mirror.nodes[&fid];
        assert_eq!(
            node.flags & FLAG_FIELD_BARE,
            0,
            "default field {fid} must not be bare"
        );
        assert_eq!(
            node.background, 0xFFF1_F5F9,
            "default field {fid} light fill"
        );
    }
    assert_ne!(
        mirror.nodes[&ta_plain].flags & exact_scene::flag::FIELDMULTILINE,
        0
    );

    // Transparent and appearance="none" fields carry FLAG_FIELD_BARE and alpha-0 fill.
    for fid in [trans, bare_trans, rgba, none, ta_trans] {
        let node = &mirror.nodes[&fid];
        assert_ne!(
            node.flags & FLAG_FIELD_BARE,
            0,
            "bare field {fid} must set FLAG_FIELD_BARE"
        );
        assert_eq!(
            node.background, 0,
            "bare field {fid} must not receive #F1F5F9 fallback"
        );
    }
    assert_ne!(
        mirror.nodes[&ta_trans].flags & exact_scene::flag::FIELDMULTILINE,
        0
    );
    assert_ne!(mirror.nodes[&rgba_border].flags & FLAG_FIELD_BARE, 0);
    assert_eq!(
        mirror.nodes[&rgba_border].background >> 24,
        0,
        "rgba(255,255,255,0) with border must stay transparent"
    );

    // light-dark(transparent, #1e293b) is transparent in light mode and #1e293b in dark mode.
    assert_ne!(mirror.nodes[&light_dark].flags & FLAG_FIELD_BARE, 0);
    assert_eq!(mirror.nodes[&light_dark].background, 0);

    // Dynamic transparent <-> solid starts solid (#e0f2fe) with FLAG_FIELD_BARE set.
    assert_ne!(mirror.nodes[&dyn_field].flags & FLAG_FIELD_BARE, 0);
    assert_eq!(mirror.nodes[&dyn_field].background, 0xFFE0_F2FE);

    // Flip dynamic field to transparent: incremental delta drops fill to 0 instead of #F1F5F9.
    let toggle_gen = mirror.nodes[&toggle].generation;
    assert!(session.press(mirror.revision, toggle, toggle_gen, 10));
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("toggle to transparent"),
    );
    assert_ne!(mirror.nodes[&dyn_field].flags & FLAG_FIELD_BARE, 0);
    assert_eq!(mirror.nodes[&dyn_field].background, 0);

    // Dark mode: default fields switch to #1e293b, light-dark switches to #1e293b,
    // while bare/transparent fields stay alpha 0.
    assert!(session.set_dark(true));
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("dark mode delta"),
    );
    for fid in [plain, ta_plain] {
        assert_eq!(
            mirror.nodes[&fid].background, 0xFF1E_293B,
            "default field {fid} dark fill"
        );
    }
    for fid in [trans, bare_trans, rgba, none, ta_trans, dyn_field] {
        assert_eq!(
            mirror.nodes[&fid].background, 0,
            "bare field {fid} stays transparent in dark"
        );
    }
    assert_eq!(mirror.nodes[&rgba_border].background >> 24, 0);
    assert_eq!(mirror.nodes[&light_dark].background, 0xFF1E_293B);

    // Back to light mode and flip dynamic field back to solid #e0f2fe.
    assert!(session.set_dark(false));
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("light mode delta"),
    );
    assert_eq!(mirror.nodes[&light_dark].background, 0);
    let toggle_gen = mirror.nodes[&toggle].generation;
    assert!(session.press(mirror.revision, toggle, toggle_gen, 20));
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("toggle back to solid"),
    );
    assert_eq!(mirror.nodes[&dyn_field].background, 0xFFE0_F2FE);
}
