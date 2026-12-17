//! Integration & P9 opt-in tests for precompiled `app.ibc` (`ibex-carrier`) on `android/hybrid`.

use exact_android::{FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, Viewport};

fn viewport() -> Viewport {
    Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    }
}

#[test]
fn non_ibc_boot_and_stub_isolation_contracts_hold() {
    let plan = contract::compile("component App\n  view\n    text \"hello\"\n")
        .expect("compile plain contract")
        .encode();
    let mut session = Session::boot_with_kept_and_ibc(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
        None,
        None,
    )
    .expect("boot without ibc");
    assert!(session.take_and_acknowledge_delta().is_some());

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let stub =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/ExactIbexBootStub.kt"))
            .unwrap();
    let real =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/ibex/ExactIbexBoot.kt"))
            .unwrap();
    let native_kt =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/Native.kt")).unwrap();
    let build_sh = std::fs::read_to_string(root.join("build.sh")).unwrap();

    assert!(
        !stub.contains("assets.open") && !stub.contains("IbexNative"),
        "non-IBC stub must carry zero asset open or IbexNative references (P9)"
    );
    assert!(
        !native_kt.contains("WithIbc"),
        "base Native.kt must carry zero IBC JNI methods (P9)"
    );
    assert!(
        real.contains("assets.open(\"app.ibc\")") && real.contains("IbexNative"),
        "real ExactIbexBoot must read app.ibc fail-closed and call IbexNative"
    );
    assert!(
        !real.contains("UnsatisfiedLinkError"),
        "ExactIbexBoot must fail closed instead of falling back on UnsatisfiedLinkError (P13)"
    );
    assert!(build_sh.contains("ExactIbexBootStub.kt"));
    assert!(build_sh.contains("ibex/ExactIbexBoot.kt"));
    assert!(build_sh.contains("Java_exact_android_IbexNative_*"));
    assert!(build_sh.contains("ibex-carrier"));
    assert!(build_sh.contains("-0 .ibc"));
}

#[cfg(not(feature = "ibex-carrier"))]
#[test]
fn non_empty_ibc_and_app_source_plans_fail_closed_without_ibex_carrier_feature() {
    let plan = contract::compile("component App\n  view\n    text \"hello\"\n")
        .expect("compile plain contract")
        .encode();
    for bad_ibc in [vec![], b"IBC0".to_vec()] {
        let err = Session::boot_with_kept_and_ibc(
            &plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            None,
            Some(bad_ibc),
        )
        .err()
        .expect("any Some(ibc) must fail closed without ibex-carrier feature");
        assert!(err.contains("ibex-carrier"), "{err}");
    }
    let src_plan = contract::compile(
        "type Out = { msg: string }\ncomponent App\n  resource r = greet(\"world\") as shape Out else empty()\n  view\n    text r.msg\n",
    )
    .expect("compile app-source contract")
    .encode();
    let err = Session::boot_with_kept_and_ibc(
        &src_plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
        None,
        None,
    )
    .err()
    .expect("app-source plan must fail closed without ibex-carrier feature");
    assert!(err.contains("ibex-carrier"), "{err}");
}

#[cfg(feature = "ibex-carrier")]
mod ibex_runtime_tests {
    use super::*;
    use exact_android::window::AndroidApp;
    use exact_js_ibex_compile::compile_module;
    use exact_scene::{Kind, Snapshot, Text};

    const NOTES_CONTRACT: &str = r#"
type Summary = {
  title: string,
  words: number,
}

component NotesApp:
  state query = "roadmap"
  resource summary = summarizeNote(query) as shape Summary else empty()
  action switchQuery:
    query = query == "roadmap" ? "shipping notes ok" : "roadmap"
  view:
    column:
      button press=switchQuery testId="switch":
        text "Switch"
      text `Title: ${summary.title}`
      text `Words: ${summary.words}`
"#;

    const NOTES_TS: &str = r#"
let turnLeak = 0;
export function summarizeNote(query: string): { title: string; words: number } {
  turnLeak += 1;
  const parts = query.trim().split(/\s+/).filter((w) => w.length > 0);
  return {
    title: `${query.toUpperCase()}#${turnLeak}`,
    words: parts.length,
  };
}
"#;

    fn scene_texts(snapshot: &Snapshot) -> Vec<String> {
        snapshot
            .all_reading_order()
            .into_iter()
            .filter_map(|id| snapshot.row::<Text>(id).map(|(_, text)| text.clone()))
            .collect()
    }

    fn button_id_and_gen(snapshot: &Snapshot) -> (u32, u32) {
        for id in snapshot.all_reading_order() {
            if let Some(item) = snapshot.item(id) {
                if item.node.kind == Kind::Button as u32 {
                    return (id, item.node.generation);
                }
            }
        }
        panic!("switch button not found");
    }

    #[test]
    fn long_list_recipe_loads_all_three_pages_across_fresh_calls() {
        let recipe = include_str!("../../../contract/reference/docs/recipes/long-lists.md");
        let block = |fence| {
            recipe
                .split_once(fence)
                .unwrap()
                .1
                .split_once("```")
                .unwrap()
                .0
        };
        let plan = contract::compile(block("```contract\n")).unwrap().encode();
        let ibc = compile_module("app.ts", block("```ts\n")).unwrap();
        let mut session = Session::boot_with_kept_and_ibc(
            &plan,
            1,
            Viewport {
                height: 400.,
                ..viewport()
            },
            SafeAreaInsets::default(),
            FixedMeasure,
            None,
            Some(ibc.bytes),
        )
        .unwrap();
        session.take_and_acknowledge_delta().expect("first page");
        let snapshot = session.snapshot();
        let list = snapshot
            .all_reading_order()
            .into_iter()
            .find(|&id| snapshot.item(id).unwrap().node.flags & exact_scene::flag::SCROLLS != 0)
            .expect("products list");
        // Jump straight between page ends, with no intervening scroll to rearm reachend.
        let mut seen = std::collections::BTreeSet::from_iter(scene_texts(snapshot));
        for (now, offset) in [(1, 600.), (2, 1800.), (3, 3000.)] {
            assert!(session.scroll(list, offset, now));
            let _ = session.take_and_acknowledge_delta();
            seen.extend(scene_texts(session.snapshot()));
        }
        assert!(seen.remove("End of list"));
        assert_eq!(seen, (1..=60).map(|n| format!("Product {n}")).collect());
        assert!(session.scroll(list, 0., 4));
        let _ = session.take_and_acknowledge_delta();
        assert!(scene_texts(session.snapshot())
            .iter()
            .any(|s| s == "Product 1"));
    }

    #[test]
    fn session_drives_precompiled_ibex_calls_on_boot_and_events_end_to_end() {
        let plan = contract::compile(NOTES_CONTRACT)
            .expect("compile notes contract")
            .encode();
        let ibc = compile_module("app.ts", NOTES_TS).expect("compile app.ts to .ibc");
        assert!(ibc.bytes.starts_with(b"IBC0"));

        let mut session = Session::boot_with_kept_and_ibc(
            &plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            None,
            Some(ibc.bytes.clone()),
        )
        .expect("boot with valid app.ibc");
        assert!(session.take_and_acknowledge_delta().is_some());

        let texts1 = scene_texts(session.snapshot());
        assert!(
            texts1.iter().any(|t| t == "Title: ROADMAP#1"),
            "initial boot must drive ibex call and render Title: ROADMAP#1; got {texts1:?}"
        );
        assert!(
            texts1.iter().any(|t| t == "Words: 1"),
            "initial boot must render Words: 1; got {texts1:?}"
        );

        let (btn_id, btn_gen) = button_id_and_gen(session.snapshot());
        let rev = session.snapshot().header.revision;
        assert!(session.press(rev, btn_id, btn_gen, 16));
        assert!(session.take_and_acknowledge_delta().is_some());

        let texts2 = scene_texts(session.snapshot());
        assert!(
            texts2.iter().any(|t| t == "Title: SHIPPING NOTES OK#1"),
            "press must drive second ibex call with stateless isolation (#1); got {texts2:?}"
        );
        assert!(
            texts2.iter().any(|t| t == "Words: 3"),
            "press must update Words: 3; got {texts2:?}"
        );

        // Multi-window shared AndroidApp session must also drive app.ibc end-to-end.
        let app = AndroidApp::from_bytes(&plan).expect("open shared AndroidApp");
        let mut win = Session::new_in_app_with_kept_and_ibc(
            &app,
            2,
            true,
            false,
            "/",
            None,
            None,
            Some(ibc.bytes),
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            || {},
        )
        .expect("boot multi-window session with valid app.ibc");
        assert!(win.take_and_acknowledge_delta().is_some());
        let win_texts = scene_texts(win.snapshot());
        assert!(
            win_texts.iter().any(|t| t == "Title: ROADMAP#1"),
            "multi-window boot must drive app.ibc; got {win_texts:?}"
        );
    }

    #[test]
    fn corrupt_empty_or_missing_ibc_fails_closed_at_boot() {
        let plan = contract::compile("component App\n  view\n    text \"hello\"\n")
            .expect("compile plain contract")
            .encode();
        let err = Session::boot_with_kept_and_ibc(
            &plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            None,
            Some(b"NOT_A_VALID_IBC_PAYLOAD".to_vec()),
        )
        .err()
        .expect("corrupt app.ibc must fail closed");
        assert!(
            err.contains("open_ibex_carrier"),
            "expected open_ibex_carrier refusal, got: {err}"
        );

        let src_plan = contract::compile(NOTES_CONTRACT)
            .expect("compile notes contract")
            .encode();
        let err_none = Session::boot_with_kept_and_ibc(
            &src_plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            None,
            None,
        )
        .err()
        .expect("app-source plan with ibc=None must fail closed");
        assert!(err_none.contains("app.ibc"), "{err_none}");

        let err_empty = Session::boot_with_kept_and_ibc(
            &src_plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            None,
            Some(Vec::new()),
        )
        .err()
        .expect("app-source plan with empty ibc must fail closed");
        assert!(err_empty.contains("empty app.ibc"), "{err_empty}");
    }

    #[test]
    fn http_to_ibex_to_http_chain_pumps_without_extra_events() {
        const CHAIN_CONTRACT: &str = r#"
type Box = { value: string }

source fetchSeed() -> Box:
  url "https://api.example/seed"

source fetchDetail(slug: string) -> Box:
  url "https://api.example/items/{slug}"

component ChainApp:
  resource seed = fetchSeed() as shape Box else empty()
  resource slug = makeSlug(seed.value) when seed.value != "" as shape Box else empty()
  resource detail = fetchDetail(slug.value) when slug.value != "" as shape Box else empty()
  view:
    column:
      text `Detail: ${detail.value}`
"#;
        const CHAIN_TS: &str = r#"
export function makeSlug(seed: string): { value: string } {
  return { value: seed ? seed.trim().toUpperCase() : "" };
}
"#;
        let plan = contract::compile(CHAIN_CONTRACT)
            .expect("compile chain contract")
            .encode();
        let ibc = compile_module("app.ts", CHAIN_TS).expect("compile chain ts");
        let mut session = Session::boot_with_kept_and_ibc(
            &plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            None,
            Some(ibc.bytes),
        )
        .expect("boot chain session");
        let reqs1 = session.take_http_requests();
        assert_eq!(reqs1.len(), 1, "expected initial seed HTTP request");
        assert_eq!(reqs1[0].url, "https://api.example/seed");

        assert!(session.complete_http(
            reqs1[0].id,
            200,
            vec![("content-type".into(), "application/json".into())],
            br#"{"value":"alpha"}"#.to_vec(),
            10,
        ));
        // Follow-on HTTP request released by the Ibex TS reply must be immediately queued
        // without injecting any unrelated UI event.
        let reqs2 = session.take_http_requests();
        assert_eq!(
            reqs2.len(),
            1,
            "HTTP -> Ibex -> HTTP must release follow-on HTTP request in the same turn"
        );
        assert_eq!(reqs2[0].url, "https://api.example/items/ALPHA");

        assert!(session.complete_http(
            reqs2[0].id,
            200,
            vec![("content-type".into(), "application/json".into())],
            br#"{"value":"loaded-ok"}"#.to_vec(),
            20,
        ));
        assert!(session.take_and_acknowledge_delta().is_some());
        let texts = scene_texts(session.snapshot());
        assert!(
            texts.iter().any(|t| t == "Detail: loaded-ok"),
            "follow-on HTTP response must land; got {texts:?}"
        );
    }

    #[test]
    fn ibex_delivery_syncs_sibling_window_auth_epoch() {
        use exact_core_engine::ibex_carrier::drive_ibex_calls_with_fence;
        use exact_core_engine::{CoreEngine, ExactApp, HostInputs};
        use exact_core_plan::StyleColumn;
        use exact_engine_api::{
            Answered, Engine, Event, Metrics, Question, StyledPlatform, Verdict,
        };
        use exact_js_api::EngineConfig;
        use exact_loader::{Exchange, Loader, Request, Transport};
        use std::sync::Arc;

        struct FixedPlatform;
        impl StyledPlatform for FixedPlatform {
            fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
                let size = r.runs.first().map_or(16.0, |run| run.style.font_size);
                let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
                Metrics::new(chars as f32 * size * 0.5, size * 1.2, size * 0.8)
            }
        }

        #[derive(Default)]
        struct RecordingTransport {
            started: Vec<String>,
            aborted: usize,
        }
        impl Transport for RecordingTransport {
            fn start(&mut self, _exchange: Exchange, request: &Request) {
                self.started.push(request.url.clone());
            }
            fn abort(&mut self, _exchange: &Exchange) {
                self.aborted += 1;
            }
        }

        const AUTH_CONTRACT: &str = r#"
routes nav
  home "/home" Home
    secret "/secret" Secret window=reuse
      when signedIn else redirect login
  login "/login" Login
  notfound NotFound

type Secret = { token: string }
type Banner = { title: string }

source fetchSecretHttp() -> Banner
  url "https://api.example/secret-http"

source fetchLoginBanner() -> Banner
  url "https://api.example/login-banner"

component App
  state signedIn = true
  action signOut
    signedIn = false
    nav = reset(nav, "/login")
  provide
    signOut = signOut
  view
    main width="100%" height="100%"
      outlet

component Home
  inject
    signOut: action
  view
    column
      button press=signOut testId="sign-out"
        text "Sign out"

component Secret
  resource secret = loadSecret("/secret") as shape Secret else empty()
  resource secretHttp = fetchSecretHttp() as shape Banner else empty()
  view
    column
      text `Secret: ${secret.token}`
      text secretHttp.title

component Login
  resource loginBanner = fetchLoginBanner() as shape Banner else empty()
  view
    text loginBanner.title

component NotFound
  view
    text "NotFound"
"#;
        const AUTH_TS: &str = r#"
export function loadSecret(path: string): { token: string } {
  return { token: path === "/secret" ? "TOP_SECRET" : "NONE" };
}
"#;
        let plan = contract::compile(AUTH_CONTRACT).expect("compile auth contract");
        let ibc = compile_module("app.ts", AUTH_TS).expect("compile auth ts");
        let app = Arc::new(ExactApp::new(plan));

        let mut win1 = CoreEngine::new(
            app.plan().clone(),
            1,
            HostInputs {
                viewport: viewport(),
                platform: Box::new(FixedPlatform),
                column: StyleColumn::Web,
            },
        )
        .expect("win1");
        win1.attach_app(Arc::clone(&app), true, || {});
        let mut win2 = CoreEngine::new(
            app.plan().clone(),
            2,
            HostInputs {
                viewport: viewport(),
                platform: Box::new(FixedPlatform),
                column: StyleColumn::Web,
            },
        )
        .expect("win2");
        win2.attach_app(Arc::clone(&app), false, || {});
        win1.open("/home").expect("open win1");
        let _ = win1.take_revision();
        win2.open_rooted("/secret").expect("open win2");
        let _ = win2.take_revision();
        let mut carrier2 = win2
            .open_ibex_carrier(ibc.bytes, EngineConfig::default())
            .expect("carrier2");
        let mut loader2 = Loader::new(1024 * 1024);
        let mut transport2 = RecordingTransport::default();
        let _ = loader2.pump(&mut win2, &mut transport2, 1);
        assert_eq!(transport2.started, vec!["https://api.example/secret-http"]);

        // Primary window signs out (advancing shared auth_epoch) BEFORE win2 answers its call.
        let sign_out_id = match win1
            .sync(Question::Find {
                test_id: "sign-out".into(),
            })
            .expect("find sign-out")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing sign-out button: {other:?}"),
        };
        assert_eq!(
            win1.post(Event::Press { node: sign_out_id }),
            Verdict::Queued
        );
        assert_eq!(win1.run(), Verdict::Accepted);
        assert_eq!(app.auth_epoch(), 1);

        // Driving win2 after sibling sign-out must sync the shared auth fence BEFORE
        // releasing calls, report fenced=true even when verdicts is empty, and allow
        // the follow-up loader.pump to abort stale HTTP work and start /login HTTP loads.
        let (verdicts, fenced) = drive_ibex_calls_with_fence(&mut win2, &mut carrier2);
        assert!(
            verdicts.is_empty(),
            "sync_auth_fence must cancel pre-sign-out calls before JS execution; verdicts={verdicts:?}"
        );
        assert!(
            fenced,
            "drive_ibex_calls_with_fence must signal when sync_auth_fence fired"
        );
        assert_eq!(
            win2.url(),
            "/login",
            "drive_ibex_calls_with_fence must sync sibling auth fence to /login"
        );
        let _ = loader2.pump(&mut win2, &mut transport2, 2);
        assert_eq!(
            transport2.aborted, 1,
            "trailing loader.pump must abort stale pre-fence HTTP request"
        );
        assert_eq!(
            transport2.started,
            vec![
                "https://api.example/secret-http",
                "https://api.example/login-banner",
            ],
            "trailing loader.pump must issue post-fence /login HTTP request"
        );
    }
}
