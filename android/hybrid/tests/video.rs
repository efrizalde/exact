//! Hostless integration & contract tests for native `<video>` (`NodeType::Video`, `Table::VideoMedia`,
//! `EXVD` delta wire tail, conditional branch arms, dynamic `src`/`paused`/`muted`/`loop`/`object-fit`,
//! and P9 opt-in build isolation).

mod wire;

#[cfg(all(exact_native, exact_video))]
mod video_tests {
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, Viewport};

    fn viewport() -> Viewport {
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        }
    }

    fn compile_plan(source: &str) -> Vec<u8> {
        contract::compile(source)
            .expect("compile video contract")
            .encode()
    }

    const VIDEO_APP: &str = r##"
component App
  state clip = "assets/videos/demo-a.mp4"
  state isPaused = false
  state isMuted = true
  state showHero = true
  action swapClip
    clip = "assets/videos/demo-b.m4v"
  action togglePause
    isPaused = !isPaused
  action toggleMute
    isMuted = !isMuted
  action toggleHero
    showHero = !showHero
  view
    column width="100%" height="100%"
      if showHero
        video clip paused=isPaused loop=true muted=isMuted playsinline=true object-fit="cover" width="100%" height=320 border-radius=16 testId="hero-video"
      button press=swapClip testId="swap"
        text "Swap"
      button press=togglePause testId="pause"
        text "Pause"
      button press=toggleMute testId="mute"
        text "Mute"
      button press=toggleHero testId="toggle-hero"
        text "Toggle"
"##;

    fn find_button(session: &Session, test_id: &str) -> (u32, u32) {
        let rev = session.snapshot().header.revision;
        let _ = rev;
        // Find by reading snapshot labels/children via test_ids in Session is private; locate by button text.
        for id in session.snapshot().all_reading_order() {
            if let Some(item) = session.snapshot().item(id) {
                for &child in &item.children {
                    if let Some((_, t)) = session.snapshot().row::<exact_scene::Text>(child) {
                        if t == test_id {
                            return (id, item.node.generation);
                        }
                    }
                }
            }
        }
        panic!("button `{test_id}` not found");
    }

    #[test]
    fn video_node_admits_in_conditional_arm_projects_dynamic_props_and_retires_cleanly() {
        let plan_bytes = compile_plan(VIDEO_APP);
        let decoded = exact_plan::Plan::decode(&plan_bytes).unwrap();
        assert!(
            exact_core_link::plan_uses_video(&decoded),
            "plan with <video> must report plan_uses_video == true"
        );

        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();

        // 1. Initial whole delta includes VideoMedia row in snapshot and EXVD tail.
        let mut mirror = crate::wire::Mirror::default();
        let d1 = session
            .take_and_acknowledge_delta()
            .expect("initial whole delta");
        let tail1 = mirror.apply(&d1).video.expect("initial EXVD video tail");
        assert!(tail1.whole);
        assert_eq!(tail1.upserts.len(), 1);
        let v1 = &tail1.upserts[0];
        assert_eq!(v1.src, "assets/videos/demo-a.mp4");
        assert_eq!(v1.fit, 3, "object-fit=cover encodes as VideoMedia.fit == 3");
        assert_eq!(v1.flags & (1 << 0), 0, "initially playing (paused=false)");
        assert_ne!(v1.flags & (1 << 1), 0, "loop=true");
        assert_ne!(v1.flags & (1 << 2), 0, "muted=true");
        assert_ne!(v1.flags & (1 << 3), 0, "playsinline=true");
        assert_ne!(v1.flags & (1 << 4), 0, "local asset marked bundled");
        let video_id = v1.node;
        let video_node = session
            .snapshot()
            .item(video_id)
            .expect("video node mounted");
        assert_eq!(video_node.node.width, 390.0);
        assert_eq!(video_node.node.height, 320.0);

        // 2. Dynamic `paused` toggle emits incremental EXVD update with paused bit set.
        let (pause_id, pause_gen) = find_button(&session, "Pause");
        assert!(session.press(session.snapshot().header.revision, pause_id, pause_gen, 10));
        let d2 = session
            .take_and_acknowledge_delta()
            .expect("delta after pause");
        let tail2 = mirror
            .apply(&d2)
            .video
            .expect("incremental EXVD tail after pause");
        assert!(!tail2.whole);
        assert_eq!(tail2.upserts.len(), 1);
        assert_ne!(tail2.upserts[0].flags & (1 << 0), 0, "paused=true");
        assert_eq!(tail2.upserts[0].src, "assets/videos/demo-a.mp4");

        // 3. Dynamic `src` switch updates src string in EXVD tail.
        let (swap_id, swap_gen) = find_button(&session, "Swap");
        assert!(session.press(session.snapshot().header.revision, swap_id, swap_gen, 20));
        let d3 = session
            .take_and_acknowledge_delta()
            .expect("delta after src swap");
        let tail3 = mirror
            .apply(&d3)
            .video
            .expect("incremental EXVD tail after src swap");
        assert_eq!(tail3.upserts[0].src, "assets/videos/demo-b.m4v");

        // 4. Dynamic `muted` toggle clears muted bit.
        let (mute_id, mute_gen) = find_button(&session, "Mute");
        assert!(session.press(session.snapshot().header.revision, mute_id, mute_gen, 30));
        let d4 = session
            .take_and_acknowledge_delta()
            .expect("delta after unmute");
        let tail4 = mirror
            .apply(&d4)
            .video
            .expect("incremental EXVD tail after unmute");
        assert_eq!(tail4.upserts[0].flags & (1 << 2), 0, "muted=false");

        // 5. Conditional unmount retires video node and emits removal in EXVD tail.
        let (toggle_id, toggle_gen) = find_button(&session, "Toggle");
        assert!(session.press(
            session.snapshot().header.revision,
            toggle_id,
            toggle_gen,
            40
        ));
        let d5 = session
            .take_and_acknowledge_delta()
            .expect("delta after conditional unmount");
        let tail5 = mirror
            .apply(&d5)
            .video
            .expect("EXVD removal tail after unmount");
        assert_eq!(tail5.removals, vec![video_id]);
        assert!(tail5.upserts.is_empty());
    }

    #[test]
    fn video_defaults_to_paused_when_neither_paused_nor_autoplay_is_authored() {
        let plan_bytes = compile_plan(
            r##"
component App
  view
    column width="100%" height="100%"
      video "assets/videos/demo.mp4" loop=true muted=true width=320 height=180
"##,
        );
        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let delta = session.take_and_acknowledge_delta().unwrap();
        let tail = crate::wire::Mirror::default()
            .apply(&delta)
            .video
            .expect("EXVD tail");
        assert_eq!(tail.upserts.len(), 1);
        assert_ne!(
            tail.upserts[0].flags & (1 << 0),
            0,
            "unauthored paused/autoplay must default to paused"
        );
    }

    #[test]
    fn video_with_autoplay_true_starts_playing_and_other_schemes_are_not_bundled() {
        let plan_bytes = compile_plan(
            r##"
component App
  view
    column width="100%" height="100%"
      video "file:///etc/passwd" autoplay=true width=320 height=180
"##,
        );
        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let delta = session.take_and_acknowledge_delta().unwrap();
        let tail = crate::wire::Mirror::default()
            .apply(&delta)
            .video
            .expect("EXVD tail");
        assert_eq!(tail.upserts.len(), 1);
        assert_eq!(tail.upserts[0].flags & (1 << 0), 0, "autoplay=true plays");
        assert_eq!(
            tail.upserts[0].flags & (1 << 4),
            0,
            "file:// URI must never be classified as bundled"
        );
    }
}

#[test]
fn audio_and_video_controls_are_refused_by_core_plan_admission() {
    let audio_plan = contract::compile(
        r#"component App
  view
    column width="100%" height="100%"
      audio "https://example.com/clip.mp3"
"#,
    )
    .unwrap();
    let audio_admit = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web)
        .admit(&audio_plan)
        .unwrap();
    assert!(
        audio_admit.missing.contains_key("node.Audio"),
        "audio must fail closed at admission: {:?}",
        audio_admit.missing
    );

    let controls_plan = contract::compile(
        r#"component App
  view
    column width="100%" height="100%"
      video "assets/videos/demo.mp4" controls=true width=320 height=180
"#,
    )
    .unwrap();
    let controls_admit = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web)
        .admit(&controls_plan)
        .unwrap();
    assert!(
        controls_admit.missing.contains_key("value.prop.controls"),
        "video controls=true must fail closed at admission: {:?}",
        controls_admit.missing
    );
}

#[test]
fn non_video_plan_has_plan_uses_video_false_and_source_contracts_hold() {
    let plain = contract::compile(
        r#"component App
  view
    column width="100%" height="100%"
      text "Hello"
"#,
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_video(&plain));

    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let stub =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/ExactVideoHostStub.kt"))
            .unwrap();
    let real = std::fs::read_to_string(
        root.join("app/src/main/java/exact/android/video/ExactVideoHost.kt"),
    )
    .unwrap();
    let build_sh = std::fs::read_to_string(root.join("build.sh")).unwrap();
    let canvas_kt =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/ExactCanvasView.kt"))
            .unwrap();

    assert!(!stub.contains("MediaPlayer"));
    assert!(!stub.contains("TextureView"));
    for needle in [
        "MediaPlayer",
        "TextureView",
        "LAYER_TYPE_HARDWARE",
        "openFd(assetPath)",
        "VIDEO_TAIL_MAGIC",
    ] {
        assert!(
            real.contains(needle),
            "video/ExactVideoHost.kt missing `{needle}`"
        );
    }
    assert!(canvas_kt.contains("KIND_VIDEO"));
    assert!(canvas_kt.contains("PorterDuff.Mode.CLEAR"));
    assert!(canvas_kt.contains("videoAncestorCheck"));
    assert!(canvas_kt.contains("videoPreLayerPunch"));
    assert!(canvas_kt.contains("node.isCovered"));
    assert!(real.contains("punchVideoDescendants"));
    assert!(real.contains("MAX_SCENE_DEPTH"));
    assert!(real.contains("projectVideoGeometry"));
    assert!(real.contains("planPreparedPlayback"));
    assert!(real.contains("collectVideoPaintOrder"));
    assert!(real.contains("VideoPositionStore"));
    assert!(real.contains("computeVideoStackZ"));
    assert!(real.contains("formatVideoErrorLog"));
    assert!(real.contains("formatVideoSetupErrorLog"));
    assert!(
        !real.contains("rootLayout.removeViewAt("),
        "ExactVideoHost.syncStackOrder must not detach live TextureViews via removeViewAt"
    );
    assert!(
        !real.contains("src=${spec.src}") && !real.contains("${e.message}"),
        "ExactVideoHost must never log raw video URLs or raw exception messages"
    );
    // Error listener must call releasePlayer(binding) to avoid leaking MediaCodec instances.
    let err_start = real
        .find("mp.setOnErrorListener")
        .expect("MediaPlayer onErrorListener");
    let err_end = err_start
        + real[err_start..]
            .find("binding.player = mp")
            .expect("onErrorListener end");
    assert!(
        real[err_start..err_end].contains("releasePlayer(binding)"),
        "MediaPlayer onErrorListener must call releasePlayer(binding) to release codecs"
    );
    // clear() on whole deltas must preserve savedPositions (only resetAll()/onDestroy() wipe them).
    let clear_start = real.find("fun clear()").expect("clear()");
    let clear_end = clear_start
        + real[clear_start..]
            .find("fun resetAll()")
            .expect("resetAll()");
    assert!(
        !real[clear_start..clear_end].contains("savedPositions.clear()"),
        "ExactVideoHost.clear() must preserve savedPositions across whole deltas"
    );
    assert!(build_sh.contains("--has-video"));
    assert!(build_sh.contains("--cfg exact_video"));
    assert!(build_sh.contains("-0 .mp4"));
    assert!(build_sh.contains("-0 .m4v"));
    assert!(build_sh.contains("ExactVideoHostStub.kt"));
    assert!(build_sh.contains("video/ExactVideoHost.kt"));

    // Line-count guard on edited Kotlin & Rust sources.
    let scene_kt =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/Scene.kt")).unwrap();
    let activity_kt =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/ExactActivity.kt"))
            .unwrap();
    let lib_rs = std::fs::read_to_string(root.join("src/lib.rs")).unwrap();
    for (name, text) in [
        ("ExactCanvasView.kt", &canvas_kt),
        ("ExactVideoHost.kt", &real),
        ("Scene.kt", &scene_kt),
        ("ExactActivity.kt", &activity_kt),
        ("lib.rs", &lib_rs),
    ] {
        assert!(
            text.lines().count() <= 1500,
            "{name} exceeds 1500 lines ({})",
            text.lines().count()
        );
    }

    // JVM regression suite for video & canvas behaviors exists outside app/src/main.
    assert!(
        root.join("tests/jvm/VideoCanvasTest.kt").is_file(),
        "expected JVM regression suite at android/hybrid/tests/jvm/VideoCanvasTest.kt"
    );
}

#[test]
fn authored_inert_stays_painted_while_covered_route_sets_flag_covered() {
    use exact_android::{FixedMeasure, Session, FLAG_COVERED};
    use exact_engine_api::{SafeAreaInsets, Viewport};
    use wire::Mirror;

    const APP: &str = r##"
routes nav
  home "/" Home
    detail "/detail" Detail
  notfound NotFound

component App
  view
    main width="100%" height="100%"
      outlet

component Home
  state dummy = 0
  action noop
    dummy = dummy + 1
  view
    column width="100%" height="100%"
      column inert=true width=200 testId="inert-col"
        text "Visible Inert Text" testId="inert-text"
        button press=noop testId="inert-btn"
          text "Inert Button"
      link href="/detail" color="#2563EB" testId="go-detail"
        text "Open Detail"

component Detail
  view
    column width="100%" height="100%"
      text "Detail View" testId="detail-text"

component NotFound
  props
    url: string
  view
    text url
"##;

    let plan = contract::compile(APP)
        .expect("compile authored-inert + covered-route app")
        .encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();

    let mut mirror = Mirror::default();
    let d1 = session
        .take_and_acknowledge_delta()
        .expect("initial delta")
        .to_vec();
    mirror.apply(&d1);

    let inert_col = mirror.any_by_test_id("inert-col")[0];
    let inert_text = mirror.any_by_test_id("inert-text")[0];
    let inert_btn = mirror.any_by_test_id("inert-btn")[0];
    let go_detail = mirror.by_test_id("go-detail").expect("go-detail link");

    // 1. Authored inert=true: `inert == true` (interaction/accessibility skipped),
    //    `FLAG_COVERED == 0` (painted on canvas!), and presses are refused.
    assert!(
        mirror.nodes[&inert_col].inert,
        "authored inert column must be inert"
    );
    assert!(
        mirror.nodes[&inert_text].inert,
        "authored inert child text must inherit inert"
    );
    assert!(
        mirror.nodes[&inert_btn].inert,
        "authored inert child button must inherit inert"
    );
    assert_eq!(
        mirror.nodes[&inert_col].flags & FLAG_COVERED,
        0,
        "authored inert column must NOT set FLAG_COVERED"
    );
    assert_eq!(
        mirror.nodes[&inert_text].flags & FLAG_COVERED,
        0,
        "authored inert child text must NOT set FLAG_COVERED"
    );
    let painted = mirror.painted();
    assert!(
        painted.contains(&inert_text),
        "authored inert text must remain in painted set"
    );
    assert!(
        !mirror.reachable().contains(&inert_btn),
        "authored inert button must stay excluded from interactive/a11y reachable set"
    );
    assert!(
        !session.press(
            mirror.revision,
            inert_btn,
            mirror.nodes[&inert_btn].generation,
            10,
        ),
        "press on authored inert button must be refused"
    );

    // 2. Push `/detail`: Home route becomes covered (`FLAG_COVERED` set AND `inert == true`),
    //    so Home is neither painted nor interactive, while Detail is both.
    assert!(session.open_url_at("/detail", 20));
    let d2 = session
        .take_and_acknowledge_delta()
        .expect("delta after pushing detail")
        .to_vec();
    mirror.apply(&d2);

    let detail_text = mirror
        .by_test_id("detail-text")
        .expect("detail text reachable");
    assert_eq!(
        mirror.nodes[&detail_text].flags & FLAG_COVERED,
        0,
        "active detail route must not be covered"
    );
    assert!(
        mirror.painted().contains(&detail_text),
        "active detail route must be painted"
    );
    assert!(
        !mirror.painted().contains(&inert_text),
        "covered Home route (and its authored-inert descendants) must NOT be painted"
    );
    assert!(
        !mirror.painted().contains(&go_detail),
        "covered Home link must NOT be painted"
    );

    // 3. Pop back to Home: FLAG_COVERED clears and authored inert text is painted again.
    assert!(session.back(30));
    let d3 = session
        .take_and_acknowledge_delta()
        .expect("delta after popping detail")
        .to_vec();
    mirror.apply(&d3);
    assert!(
        mirror.painted().contains(&inert_text),
        "after popping detail, authored inert text must paint again"
    );
    assert!(
        mirror.nodes[&inert_text].inert,
        "after popping detail, authored inert text remains non-interactive"
    );
}

#[cfg(all(exact_native, exact_video))]
#[test]
fn video_nested_below_depth_64_mounts_and_emits_exvd() {
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, Viewport};

    // Nest a video 68 columns deep (exceeding the legacy 64-level cap, within core's 128-level layout depth).
    let mut src = String::from("component App\n  view\n");
    for d in 0..68 {
        let indent = "  ".repeat(d + 2);
        src.push_str(&format!("{indent}column width=250 height=150\n"));
    }
    let leaf_indent = "  ".repeat(70);
    src.push_str(&format!(
        "{leaf_indent}video \"assets/videos/deep.mp4\" muted=true loop=true width=120 height=60 testId=\"deep-video\"\n"
    ));

    let plan = contract::compile(&src)
        .expect("compile deep video")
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
    .unwrap();
    let delta = session.take_and_acknowledge_delta().expect("initial delta");
    let tail = wire::Mirror::default()
        .apply(&delta)
        .video
        .expect("decoded EXVD tail");
    assert_eq!(tail.upserts.len(), 1);
    let vid = tail.upserts[0].node;
    let mut depth = 0usize;
    let mut cur = session.snapshot().parent(vid);
    while let Some(p) = cur {
        depth += 1;
        cur = session.snapshot().parent(p);
    }
    assert!(depth >= 68, "expected video depth >= 68, got {depth}");
}

#[cfg(all(not(exact_core_product), not(exact_video)))]
#[test]
fn unlinked_video_plan_fails_closed_without_exact_video_cfg() {
    let plan = contract::compile(
        r#"component App
  view
    column width="100%" height="100%"
      video "assets/videos/demo.mp4" muted=true loop=true width=320 height=180
"#,
    )
    .unwrap()
    .encode();
    let err = exact_android::Session::boot(
        &plan,
        1,
        exact_engine_api::Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        exact_engine_api::SafeAreaInsets::default(),
        exact_android::FixedMeasure,
    )
    .err()
    .expect("plan with <video> must fail closed without --cfg exact_video");
    assert!(err.contains("exact_video"), "{err}");
}
