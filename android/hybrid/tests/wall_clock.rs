//! Hostless integration and P9 contract tests for Android standalone `exactTime()` wall-clock,
//! UTC offset, IANA time zone, and BCP 47 locale seeding (`LLP 1027.000.000`).

mod wire;

use exact_android::{BootInputs, FixedMeasure, Session, WallClockSample};
use exact_engine_api::{SafeAreaInsets, Viewport};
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

const WALL_CLOCK_APP: &str = r##"
component App:
  resource wall = exactTime()
  view:
    column width="100%" height="100%"
      text `${wall.epochAtZero}` testId="epoch"
      text `${wall.utcOffset}` testId="offset"
      text wall.timeZone testId="zone"
      text wall.locale testId="locale"
      text wall.formatLocale testId="format"
      text wall.resolvedLocale testId="resolved"
"##;

const WALL_CLOCK_FETCH_APP: &str = r##"
type ClockInfo = {
  label: string,
}

source fetchClock(tz: string) -> ClockInfo:
  url "http://127.0.0.1:8787/clock?tz={tz}"

component App:
  resource wall = exactTime()
  resource info = fetchClock(wall.timeZone) as shape ClockInfo else empty(label="loading")
  view:
    column width="100%" height="100%"
      text `${wall.epochAtZero}` testId="epoch"
      text wall.timeZone testId="zone"
      text info.label testId="label"
"##;

const STATIC_APP: &str = r##"
component App:
  view:
    column width="100%" height="100%"
      text "Hello" testId="hello"
"##;

fn read_text(mirror: &Mirror, test_id: &str) -> String {
    let id = mirror
        .by_test_id(test_id)
        .unwrap_or_else(|| panic!("missing node with testId={test_id}"));
    mirror.nodes[&id].text.clone()
}

fn sample(
    epoch_ms: f64,
    utc_offset_minutes: f64,
    time_zone: &str,
    locale: &str,
    format_locale: &str,
) -> WallClockSample {
    WallClockSample {
        epoch_ms,
        utc_offset_minutes,
        time_zone: time_zone.into(),
        locale: locale.into(),
        format_locale: format_locale.into(),
    }
}

fn launch(clock: WallClockSample) -> BootInputs<'static> {
    BootInputs {
        wall_clock: Some(clock),
        ..Default::default()
    }
}

#[test]
fn launch_seed_populates_exact_time_only_for_this_boot() {
    let plan = compile_plan(WALL_CLOCK_APP);
    let singapore = sample(
        1_765_883_820_000.0,
        480.0,
        "Asia/Singapore",
        "en-SG",
        "en-SG",
    );

    let mut session = Session::boot_with_inputs(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
        launch(singapore),
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));
    assert_eq!(read_text(&mirror, "epoch"), "1765883820000");
    assert_eq!(read_text(&mirror, "offset"), "480");
    assert_eq!(read_text(&mirror, "zone"), "Asia/Singapore");
    assert_eq!(read_text(&mirror, "locale"), "en-SG");
    assert_eq!(read_text(&mirror, "format"), "en-SG");
    assert_eq!(read_text(&mirror, "resolved"), "en-SG");

    let mut unseeded = Session::boot(
        &plan,
        3,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut unseeded_mirror = Mirror::default();
    unseeded_mirror.apply(
        &unseeded
            .take_and_acknowledge_delta()
            .expect("unseeded delta"),
    );
    assert_eq!(read_text(&unseeded_mirror, "epoch"), "0");
    assert_eq!(read_text(&unseeded_mirror, "offset"), "0");
    assert_eq!(read_text(&unseeded_mirror, "zone"), "UTC");
    assert_eq!(read_text(&unseeded_mirror, "locale"), "en-US");
}

#[test]
fn failed_boot_discards_its_wall_clock() {
    assert!(Session::boot_with_inputs(
        &[],
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
        launch(sample(
            1_765_883_820_000.0,
            480.0,
            "Asia/Singapore",
            "en-SG",
            "en-SG"
        ))
    )
    .is_err());
    let mut next = Session::boot(
        &compile_plan(WALL_CLOCK_APP),
        2,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&next.take_and_acknowledge_delta().expect("unseeded delta"));
    assert_eq!(read_text(&mirror, "zone"), "UTC");
    assert_eq!(read_text(&mirror, "epoch"), "0");
    assert_eq!(read_text(&mirror, "offset"), "0");
    assert_eq!(read_text(&mirror, "locale"), "en-US");
}

#[test]
fn negative_fractional_offsets_and_locale_normalization_apply_cleanly() {
    let plan = compile_plan(WALL_CLOCK_APP);

    for (epoch, offset, zone, locale, format, exp_offset, exp_zone, exp_locale, exp_format) in [
        (
            1_700_000_000_000.0,
            -210.0,
            "America/St_Johns",
            "en_CA@calendar=gregorian",
            "",
            "-210",
            "America/St_Johns",
            "en-CA",
            "en-CA",
        ),
        (
            1_700_000_000_000.0,
            345.0,
            "Asia/Kathmandu",
            "en-US",
            "ne-NP",
            "345",
            "Asia/Kathmandu",
            "en-US",
            "ne-NP",
        ),
        (
            1_700_000_000_000.0,
            -0.0,
            "UTC",
            "zh_Hans_CN",
            "zh_Hans_CN",
            "0",
            "UTC",
            "zh-Hans-CN",
            "zh-Hans-CN",
        ),
    ] {
        let mut session = Session::boot_with_inputs(
            &plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            launch(sample(epoch, offset, zone, locale, format)),
        )
        .unwrap();
        let mut mirror = Mirror::default();
        mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));
        assert_eq!(read_text(&mirror, "offset"), exp_offset);
        assert_eq!(read_text(&mirror, "zone"), exp_zone);
        assert_eq!(read_text(&mirror, "locale"), exp_locale);
        assert_eq!(read_text(&mirror, "format"), exp_format);
        assert_eq!(read_text(&mirror, "resolved"), exp_locale);
    }
}

#[test]
fn missing_or_malformed_zone_locale_and_time_keep_safe_defaults() {
    let plan = compile_plan(WALL_CLOCK_APP);

    // Valid time with empty/malformed zone and locale keeps UTC / en-US defaults.
    for (zone, locale, format) in [
        ("", "", ""),
        ("bad zone", "und", "POSIX"),
        ("Etc/Bad\0Zone", "en__CA", "12_CA"),
        (&"A/".repeat(40), "en_!", "en_CA1234567"),
    ] {
        let mut session = Session::boot_with_inputs(
            &plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            launch(sample(1_700_000_000_000.0, 480.0, zone, locale, format)),
        )
        .unwrap();
        let mut mirror = Mirror::default();
        mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));
        assert_eq!(read_text(&mirror, "epoch"), "1700000000000");
        assert_eq!(read_text(&mirror, "offset"), "480");
        assert_eq!(read_text(&mirror, "zone"), "UTC");
        assert_eq!(read_text(&mirror, "locale"), "en-US");
        assert_eq!(read_text(&mirror, "format"), "en-US");
        assert_eq!(read_text(&mirror, "resolved"), "en-US");
    }

    // Out-of-range or non-finite time fields are ignored without corrupting valid place fields.
    for (epoch, offset) in [
        (f64::NAN, 480.0),
        (-1.0, 480.0),
        (f64::INFINITY, 480.0),
        (1_700_000_000_000.0, 1081.0),
        (1_700_000_000_000.0, -1081.0),
        (1_700_000_000_000.0, f64::NAN),
    ] {
        let mut session = Session::boot_with_inputs(
            &plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
            launch(sample(epoch, offset, "Asia/Tokyo", "ja-JP", "ja-JP")),
        )
        .unwrap();
        let mut mirror = Mirror::default();
        mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));
        assert_eq!(read_text(&mirror, "epoch"), "0");
        assert_eq!(read_text(&mirror, "offset"), "0");
        assert_eq!(read_text(&mirror, "zone"), "Asia/Tokyo");
        assert_eq!(read_text(&mirror, "locale"), "ja-JP");
    }
}

#[test]
fn runtime_refresh_updates_exact_time_subtracts_elapsed_and_suppresses_jitter() {
    let plan = compile_plan(WALL_CLOCK_APP);
    let mut session = Session::boot_with_inputs(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
        launch(sample(
            1_765_883_820_000.0,
            480.0,
            "Asia/Singapore",
            "en-SG",
            "en-SG",
        )),
    )
    .unwrap();
    session.set_test_clock_ms(0.0);

    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));
    let initial_rev = mirror.revision;
    assert_eq!(read_text(&mirror, "offset"), "480");
    assert_eq!(read_text(&mirror, "zone"), "Asia/Singapore");

    // 5 seconds elapsed with wall clock matching within 20 ms jitter: skips update_host_facts,
    // emits no delta, and leaves revision unchanged.
    session.set_test_clock_ms(5_000.0);
    assert!(
        !session.refresh_wall_clock(
            sample(
                1_765_883_825_020.0,
                480.0,
                "Asia/Singapore",
                "en-SG",
                "en-SG"
            ),
            5_000,
        ),
        "sub-100ms clock jitter must skip update_host_facts"
    );
    assert!(session.take_and_acknowledge_delta().is_none());
    assert_eq!(mirror.revision, initial_rev);

    // Time zone and locale switch at 10 seconds elapsed: epochAtZero subtracts elapsed_ms.
    session.set_test_clock_ms(10_000.0);
    assert!(session.refresh_wall_clock(
        sample(
            1_765_883_830_000.0,
            -210.0,
            "America/St_Johns",
            "fr-CA",
            "en-CA"
        ),
        10_000,
    ));
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("delta after timezone refresh"),
    );
    assert_eq!(read_text(&mirror, "epoch"), "1765883820000");
    assert_eq!(read_text(&mirror, "offset"), "-210");
    assert_eq!(read_text(&mirror, "zone"), "America/St_Johns");
    assert_eq!(read_text(&mirror, "locale"), "fr-CA");
    assert_eq!(read_text(&mirror, "format"), "en-CA");
    assert_eq!(read_text(&mirror, "resolved"), "fr-CA");

    // Identical repeat refresh is also a zero-settle no-op.
    assert!(!session.refresh_wall_clock(
        sample(
            1_765_883_830_000.0,
            -210.0,
            "America/St_Johns",
            "fr-CA",
            "en-CA"
        ),
        15_000,
    ));
    assert!(session.take_and_acknowledge_delta().is_none());

    // Static plan without exactTime() ignores launch seed and runtime refresh cleanly.
    let static_plan = compile_plan(STATIC_APP);
    let mut static_session = Session::boot_with_inputs(
        &static_plan,
        2,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
        launch(sample(
            1_765_883_820_000.0,
            480.0,
            "Asia/Singapore",
            "en-SG",
            "en-SG",
        )),
    )
    .unwrap();
    let _ = static_session.take_and_acknowledge_delta();
    assert!(!static_session.refresh_wall_clock(
        sample(
            1_765_883_830_000.0,
            -210.0,
            "America/St_Johns",
            "fr-CA",
            "en-CA"
        ),
        10_000,
    ));
    assert!(static_session.take_and_acknowledge_delta().is_none());
}

#[test]
fn refresh_uses_non_pausing_loader_clock_while_epoch_uses_session_elapsed_clock() {
    let plan = compile_plan(WALL_CLOCK_FETCH_APP);
    let mut session = Session::boot_with_inputs(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
        launch(sample(
            1_765_883_820_000.0,
            480.0,
            "Asia/Singapore",
            "en-SG",
            "en-SG",
        )),
    )
    .unwrap();
    session.set_test_clock_ms(0.0);
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));

    // Cache the initial Asia/Singapore fetch for 60 seconds at loader_now_ms = 0.
    let reqs0 = session.take_http_requests();
    assert_eq!(reqs0.len(), 1);
    assert!(reqs0[0].url.contains("Singapore"));
    assert!(session.complete_http(
        reqs0[0].id,
        200,
        vec![
            ("content-type".into(), "application/json".into()),
            ("cache-control".into(), "max-age=60".into()),
        ],
        br#"{"label":"sg-v1"}"#.to_vec(),
        0,
    ));
    mirror.apply(&session.take_and_acknowledge_delta().expect("sg-v1 delta"));
    assert_eq!(read_text(&mirror, "label"), "sg-v1");

    // Switch to America/St_Johns at elapsed_ms = 5s, loader_now_ms = 5s.
    session.set_test_clock_ms(5_000.0);
    assert!(session.refresh_wall_clock(
        sample(
            1_765_883_825_000.0,
            -210.0,
            "America/St_Johns",
            "en-CA",
            "en-CA"
        ),
        5_000,
    ));
    let reqs1 = session.take_http_requests();
    assert_eq!(reqs1.len(), 1);
    assert!(reqs1[0].url.contains("St_Johns"));
    assert!(session.complete_http(
        reqs1[0].id,
        200,
        vec![("content-type".into(), "application/json".into())],
        br#"{"label":"stj"}"#.to_vec(),
        5_000,
    ));
    mirror.apply(&session.take_and_acknowledge_delta().expect("stj delta"));
    assert_eq!(read_text(&mirror, "label"), "stj");

    // Simulate 80s spent backgrounded: paused session elapsed clock is only 10_000 ms, while
    // non-pausing monotonic loader_now_ms is 90_000 ms (past the 60s max-age).
    session.set_test_clock_ms(10_000.0);
    assert!(session.refresh_wall_clock(
        sample(
            1_765_883_830_000.0,
            480.0,
            "Asia/Singapore",
            "en-SG",
            "en-SG"
        ),
        90_000,
    ));
    mirror.apply(
        &session
            .take_and_acknowledge_delta()
            .expect("sg return delta"),
    );
    // epochAtZero derives from session elapsed_ms (10s), not loader_now_ms (90s).
    assert_eq!(read_text(&mirror, "epoch"), "1765883820000");
    assert_eq!(read_text(&mirror, "zone"), "Asia/Singapore");
    // Loader received non-pausing loader_now_ms (90s > 60s max-age), so the stale cache entry
    // expired and a fresh HTTP request was issued.
    let reqs2 = session.take_http_requests();
    assert_eq!(
        reqs2.len(),
        1,
        "refresh_wall_clock must pass non-pausing loader_now_ms so expired cache entries refetch"
    );
    assert!(reqs2[0].url.contains("Singapore"));
}

#[test]
fn android_wall_clock_kotlin_and_build_script_contracts_hold() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let activity =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/ExactActivity.kt"))
            .unwrap();
    let real = std::fs::read_to_string(
        root.join("app/src/main/java/exact/android/clock/ExactWallClock.kt"),
    )
    .unwrap();
    let stub =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/ExactWallClockStub.kt"))
            .unwrap();
    let jni_rs = std::fs::read_to_string(root.join("src/jni/wall_clock.rs")).unwrap();
    let build_sh = std::fs::read_to_string(root.join("build.sh")).unwrap();
    let proguard = std::fs::read_to_string(root.join("app/proguard-rules.pro")).unwrap();

    assert!(
        activity.lines().count() <= 1500,
        "ExactActivity.kt must stay at or under 1500 lines"
    );
    for needle in [
        "wallClockHost(this, owner, { sessionHandle }, { nowMs() }) { drainOwner() }",
        "if (EXACT_WALL_CLOCK) wallClock?.register()",
        "if (EXACT_WALL_CLOCK) wallClock?.onPause()",
        "if (EXACT_WALL_CLOCK) wallClock?.onResume()",
        "if (EXACT_WALL_CLOCK) wallClock?.onConfigurationChanged()",
        "if (EXACT_WALL_CLOCK) wallClock?.onDestroy()",
    ] {
        assert!(
            activity.contains(needle),
            "ExactActivity.kt missing wall-clock hook `{needle}`"
        );
    }
    for needle in [
        "WallClockNative.create",
        "WallClockNative.refresh",
        "elapsedMs()",
        "Intent.ACTION_TIMEZONE_CHANGED",
        "Intent.ACTION_TIME_CHANGED",
        "intent.getStringExtra(\"time-zone\")",
        "TimeZone.getDefault()",
        "Locale.getDefault(Locale.Category.DISPLAY)",
        "Locale.getDefault(Locale.Category.FORMAT)",
    ] {
        assert!(
            real.contains(needle),
            "clock/ExactWallClock.kt missing contract `{needle}`"
        );
    }
    for boot in ["ExactIbexBootStub.kt", "ibex/ExactIbexBoot.kt"] {
        let path = root.join("app/src/main/java/exact/android").join(boot);
        let source = std::fs::read_to_string(path).unwrap();
        assert!(
            source.contains("if (EXACT_WALL_CLOCK)")
                && source.contains("return createWithWallClock("),
            "{boot}"
        );
    }
    // P9 zero-cost stub carries no TimeZone, Locale, BroadcastReceiver, or JNI references.
    for forbidden in ["TimeZone", "Locale", "BroadcastReceiver", "WallClockNative"] {
        assert!(
            !stub.contains(forbidden),
            "ExactWallClockStub.kt must not reference `{forbidden}`"
        );
    }
    assert!(build_sh.contains("--has-wall-clock"));
    assert!(build_sh.contains("--cfg exact_wall_clock"));
    assert!(build_sh.contains("ExactWallClockStub.kt"));
    assert!(build_sh.contains("clock/ExactWallClock.kt"));
    assert!(build_sh.contains("Java_exact_android_WallClockNative_*;"));
    assert!(build_sh.contains("ExactWallClockStubKt.class"));
    assert!(proguard.contains("exact.android.WallClockNative"));
    assert!(jni_rs.contains("Java_exact_android_WallClockNative_create"));
    assert!(jni_rs.contains("Java_exact_android_WallClockNative_refresh"));
}
