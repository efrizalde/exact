use super::{frame_metrics, json, kept_parts, RenderWorkload, KEPT, MAX_REPORT_SEEN};
use crate::{Command, Options, Start};
use exact_game_core::{
    data,
    math::{Pose, Vec2, Vec3},
    Camera, Game, Identity, Input, Lens, Present, Read, Registration, Settings, ViewTick, World,
};
use exact_game_render_core::{Place, Renderer};
use std::time::Instant;

#[test]
fn timed_input_needs_a_duration_and_no_held_options() {
    let parse = |s: &str| Command::parse(s.split_whitespace().map(String::from));
    assert!(parse("--input keys --seconds 2").is_ok());
    assert!(parse("--offscreen --seconds 2 --input keys").is_ok());
    assert!(parse("--held --input keys --ticks 5 --hash").is_ok());
    for flags in [
        "",
        "--offscreen",
        "--held --seconds 2",
        "--seconds 2 --ticks 0",
        "--seconds 2 --ticks 4",
        "--seconds 2 --save out",
        "--seconds 2 --screenshot out",
        #[cfg(debug_assertions)]
        "--seconds 2 --reload-stdio",
    ] {
        assert!(parse(&format!("--input keys {flags}")).is_err(), "{flags}");
    }
}

#[test]
fn timing_takes_only_device_events_in_script_order() {
    let events = |text: &str| super::timed_input(super::script(text).unwrap());
    assert_eq!(
        events("1 key KeyD down\n1 key KeyD up").unwrap(),
        [
            (1, crate::Event::Key("KeyD".into(), true)),
            (1, crate::Event::Key("KeyD".into(), false))
        ]
    );
    for step in ["draw 0.5", "size 12x12 2", "args 00"] {
        let why = events(&format!("6 {step}")).unwrap_err();
        assert!(why.contains("tick 6") && why.contains("--held"), "{why}");
    }
}

#[test]
fn an_envelope_length_that_overflows_is_malformed() {
    let mut bytes = KEPT.to_vec();
    bytes.extend_from_slice(&u64::MAX.to_le_bytes());
    assert!(kept_parts(&bytes)
        .unwrap_err()
        .contains("durable save is cut short"));
}

#[test]
fn render_workload_counts_instanced_inputs_and_leaves_indirect_sizes_unknown() {
    use exact_gpu_device::{Command::*, ComputePassDesc, Handle, PassDesc, Span};

    let span = |start, end| Span { start, end };
    let pass = |pass| {
        BeginRenderPass(PassDesc {
            pass,
            colors: vec![],
            depth: None,
            reads: vec![],
        })
    };
    let buffer = Handle::new(0, 1);
    let commands = [
        BeginComputePass(ComputePassDesc {
            reads: vec![],
            writes: vec![],
            pass: 0,
        }),
        DispatchWorkgroupsIndirect(buffer, 0),
        EndComputePass,
        pass(1),
        Draw(span(3, 7), span(5, 8)),
        DrawIndexed(span(4, 10), -2, span(2, 7)),
        DrawIndexed(span(0, 3), 0, span(2, 2)),
        EndRenderPass,
        pass(2),
        DrawIndirect(buffer, 12),
        DrawIndexedIndirect(buffer, 28),
        EndRenderPass,
    ];
    let expected = RenderWorkload {
        render_passes: 2,
        draws: 5,
        direct_indices: 30,
        direct_vertices: 12,
        indirect_draws: 2,
    };
    assert_eq!(RenderWorkload::count(&commands), expected);

    // Seed a lost instance range and an indirect draw mistaken for a direct one.
    let mut seeded = commands.clone();
    seeded[5] = DrawIndexed(span(4, 10), -2, span(2, 3));
    assert_ne!(RenderWorkload::count(&seeded), expected);
    let mut seeded = commands;
    seeded[9] = Draw(span(0, 0), span(0, 0));
    assert_ne!(RenderWorkload::count(&seeded), expected);

    let large = Draw(span(0, u32::MAX), span(0, u32::MAX));
    let work = RenderWorkload::count(&[large.clone(), large]);
    assert_eq!(work.direct_vertices, 2 * u128::from(u32::MAX).pow(2));
}

struct MiniReportGame;

impl Game for MiniReportGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            // On-screen sprite with quote in instance name (tests JSON escaping + on_screen=true).
            out.instance("hero\"a")
                .look(Place(Pose::IDENTITY))
                .look(exact_game_2d::Sprite::cell(0, Vec2::splat(2.0)));
            // Off-screen sprite well outside the orthographic view.
            out.instance("far")
                .look(Place(Pose {
                    translation: Vec3::new(100.0, 100.0, 0.0),
                    ..Pose::IDENTITY
                }))
                .look(exact_game_2d::Sprite::cell(0, Vec2::splat(2.0)));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(10.0)));
    }
}

fn mini_options() -> Options<MiniReportGame> {
    let atlas = exact_game_2d::Atlas::new([1, 1], [1, 1], vec![255, 255, 255, 255]);
    Options {
        title: "mini",
        start: Start::new(Identity::default(), ())
            .seed(1)
            .producers(move |r: &mut Renderer| {
                r.add(exact_game_2d::Sprites::new(atlas.clone()));
            }),
        bindings: None,
        size: [64.0, 64.0],
    }
}

#[test]
fn json_preserves_legacy_fields_and_adds_bounded_seen_entries() {
    let cmd = Command::parse(["--held", "--ticks", "2", "--report", "shot.json"].map(String::from))
        .unwrap();
    let (_world, drawn) = super::run_on_by(
        &mini_options(),
        &cmd,
        None,
        &mut Instant::now(),
        &mut |_| Ok(Box::new(())),
    )
    .unwrap();
    let text = json(&drawn);
    for key in [
        "\"tick\":2",
        "\"hash\":\"",
        "\"pixels\":[64, 64]",
        "\"phase\":1",
        "\"view_id\":0",
        "\"total_entries\":2",
        "\"truncated\":false",
        "\"seen\":[",
        "\"frames\":[",
        "\"colours\":[",
        "\"records\":[",
        r#""render_workload":{"render_passes":1,"draws":1,"direct_indices":0,"direct_vertices":12,"indirect_draws":0}"#,
    ] {
        assert!(text.contains(key), "missing {key} in {text}");
    }
    assert!(
        text.contains("\"owner\":\"instance:0:4294967295:hero\\\"a\""),
        "owner must escape quotes cleanly: {text}"
    );
    assert!(
        text.contains("\"on_screen\":true") && text.contains("\"on_screen\":false"),
        "must distinguish on-screen and off-screen look entries: {text}"
    );

    // Verify truncation cap at 4096 entries.
    let mut big = drawn;
    let sample = big.report.seen[0].clone();
    while big.report.seen.len() < MAX_REPORT_SEEN + 4 {
        big.report.seen.push(sample.clone());
    }
    let big_json = json(&big);
    assert!(
        big_json.contains(&format!("\"total_entries\":{}", MAX_REPORT_SEEN + 4)),
        "must report total_entries before cap"
    );
    assert!(big_json.contains("\"truncated\":true"));
    let seen_part = big_json
        .split("\"seen\":[")
        .nth(1)
        .unwrap()
        .split("],\"frames\":[")
        .next()
        .unwrap();
    assert_eq!(seen_part.matches("\"producer\":").count(), MAX_REPORT_SEEN);
    let _ = data::encode(&0u32);
}

#[test]
fn frame_metrics_reports_luma_percentiles_clipping_and_halves() {
    // 4x2 image: left half bright warm (240, 200, 120), right half dark (40, 40, 50),
    // with one clipped white pixel at (0, 0).
    let mut rgba = Vec::with_capacity(4 * 2 * 4);
    for y in 0..2 {
        for x in 0..4 {
            if x == 0 && y == 0 {
                rgba.extend_from_slice(&[255, 255, 255, 255]);
            } else if x < 2 {
                rgba.extend_from_slice(&[240, 200, 120, 255]);
            } else {
                rgba.extend_from_slice(&[40, 40, 50, 255]);
            }
        }
    }
    let m = frame_metrics(&rgba, 4, 2);
    assert!((m.clipped_pct - 12.5).abs() < 0.01);
    assert!(m.left_mean_luma > m.right_mean_luma + 150.0);
    assert!(m.p99 >= 254.0 && m.p5 <= 42.0);
    // W1 check: swapping green/blue channel weights would change luma substantially.
    let green_only = [0u8, 255, 0, 255];
    let blue_only = [0u8, 0, 255, 255];
    let mg = frame_metrics(&green_only, 1, 1);
    let mb = frame_metrics(&blue_only, 1, 1);
    assert!(mg.mean_luma > 180.0 && mb.mean_luma < 25.0);
}
