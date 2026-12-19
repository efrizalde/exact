//! Android gradient selection, scheme changes and the bytes received by the canvas.

use exact_engine_api::{SafeAreaInsets, Viewport};

fn viewport() -> Viewport {
    Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    }
}

#[test]
fn a_plain_app_omits_the_gradient_table_and_shader() {
    let plain = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    assert!(
        !exact_core_link::plan_uses_gradient(&plain),
        "Hello/plain plan must report plan_uses_gradient == false (P9)"
    );
    let mut session = exact_android::Session::boot(
        &plain.encode(),
        1,
        viewport(),
        SafeAreaInsets::default(),
        exact_android::FixedMeasure,
    )
    .unwrap();
    let delta = session.take_and_acknowledge_delta().expect("initial delta");
    assert!(
        !delta.windows(4).any(|w| w == 0x4558_4752u32.to_le_bytes()),
        "non-gradient plan must emit 0 EXGR bytes (P9)"
    );

    let stub = include_str!("../app/src/main/java/exact/android/ExactGradientsStub.kt");
    let build_sh = include_str!("../build.sh");
    assert!(
        !stub.contains("HashMap")
            && !stub.contains("android.graphics.LinearGradient")
            && !stub.contains("LinearGradient(")
            && !stub.contains("Shader")
            && !stub.contains("0x45584752"),
        "ExactGradientsStub.kt must carry zero maps, shaders, or wire constants (P9)"
    );
    assert!(build_sh.contains("--has-gradients"));
    assert!(build_sh.contains("--cfg exact_gradients"));
    assert!(build_sh.contains("ExactGradientsStub.kt"));
    assert!(build_sh.contains("gradients/ExactGradients.kt"));
}

#[cfg(all(not(exact_core_product), not(all(exact_native, exact_gradients))))]
#[test]
fn gradient_plan_fails_closed_without_exact_gradients_cfg() {
    let plan = contract::compile(
        "component App:\n  view:\n    view width=120 height=60 background-image=\"linear-gradient(to bottom, #112233, #445566)\"\n",
    )
    .unwrap();
    let err = exact_android::Session::boot(
        &plan.encode(),
        1,
        viewport(),
        SafeAreaInsets::default(),
        exact_android::FixedMeasure,
    )
    .err()
    .expect("gradient plan must fail closed without --cfg exact_native --cfg exact_gradients");
    assert!(
        err.contains("exact_gradients"),
        "expected exact_gradients refusal, got: {err}"
    );
}

#[cfg(all(exact_native, exact_gradients, exact_android_canvas))]
mod wire;

#[cfg(all(exact_native, exact_gradients, exact_android_canvas))]
mod gradient_wire_tests {
    use super::{viewport, wire};
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::SafeAreaInsets;
    use wire::gradients::{decode_gradient_tail, decode_gradient_tail_prefix, GRADIENT_TAIL_MAGIC};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn find_by_test_id(mirror: &wire::Mirror, test_id: &str) -> u32 {
        mirror
            .nodes
            .iter()
            .find_map(|(&id, node)| (node.test_id == test_id).then_some(id))
            .unwrap_or_else(|| panic!("missing testId `{test_id}`"))
    }

    #[test]
    fn linear_gradient_angles_and_multi_stop_positions_encode_and_decode() {
        let src = r##"component App:
  view:
    column:
      view testId="down" width=100 height=80 background-image="linear-gradient(to bottom, #ff0000, #0000ff)"
      view testId="right" width=120 height=60 background-image="linear-gradient(to right, #ff0000 0%, #00ff00 50%, #0000ff 100%)"
      view testId="diag" width=100 height=100 background-image="linear-gradient(135deg, #112233, #445566)"
      view testId="scrim" width=240 height=120 background-image="linear-gradient(to top, rgba(0, 0, 0, 0.8) 0%, transparent 50%)"
"##;
        let plan = contract::compile(src).expect("compile gradient angles");
        assert!(exact_core_link::plan_uses_gradient(&plan));

        let mut session = Session::boot(
            &plan.encode(),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .expect("boot gradient session");
        let delta = session.take_and_acknowledge_delta().expect("initial delta");
        let mut mirror = wire::Mirror::default();
        mirror.apply(&delta);
        let tail = mirror.gradients.as_ref().expect("EXGR tail emitted");
        assert!(tail.whole);
        assert!(tail.removals.is_empty());
        assert_eq!(tail.upserts.len(), 4);

        let by_id = |name: &str| {
            let id = find_by_test_id(&mirror, name);
            tail.upserts
                .iter()
                .find(|r| r.node == id)
                .unwrap_or_else(|| panic!("missing EXGR row for `{name}`"))
        };

        let down = by_id("down");
        assert!(close(down.start_x, 0.5) && close(down.start_y, 0.0));
        assert!(close(down.end_x, 0.5) && close(down.end_y, 1.0));
        assert_eq!(down.stops, vec![(0.0, 0xFFFF_0000), (1.0, 0xFF00_00FF)]);

        let right = by_id("right");
        assert!(close(right.start_x, 0.0) && close(right.start_y, 0.5));
        assert!(close(right.end_x, 1.0) && close(right.end_y, 0.5));
        assert_eq!(
            right.stops,
            vec![(0.0, 0xFFFF_0000), (0.5, 0xFF00_FF00), (1.0, 0xFF00_00FF)]
        );

        let diag = by_id("diag");
        assert!(close(diag.start_x, 0.0) && close(diag.start_y, 0.0));
        assert!(close(diag.end_x, 1.0) && close(diag.end_y, 1.0));
        assert_eq!(diag.stops, vec![(0.0, 0xFF11_2233), (1.0, 0xFF44_5566)]);

        let scrim = by_id("scrim");
        assert!(close(scrim.start_x, 0.5) && close(scrim.start_y, 1.0));
        assert!(close(scrim.end_x, 0.5) && close(scrim.end_y, 0.0));
        assert_eq!(
            scrim.stops,
            vec![(0.0, 0xCC00_0000), (0.5, 0x0000_0000), (1.0, 0x0000_0000)]
        );
    }

    #[test]
    fn light_dark_gradient_tracks_theme_toggle_none_removal_and_quiet_edits() {
        let src = r##"component App:
  state enabled = true
  state taps = 0
  action toggle:
    enabled = !enabled
  action bump:
    taps = taps + 1
  view:
    column:
      button "Toggle" testId="toggle" press=toggle
      button "Bump" testId="bump" press=bump
      text (taps == 0 ? "zero" : "nonzero") testId="count"
      view testId="card" width=160 height=80 border-radius=16 background-color=(taps == 0 ? "#112233" : "#445566") background-image=(enabled ? "linear-gradient(to bottom, light-dark(#ff0000, #00ff00), light-dark(#0000ff, #ffffff))" : "none")
"##;
        let plan = contract::compile(src).expect("compile light-dark gradient");
        let mut session = Session::boot(
            &plan.encode(),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .expect("boot");

        let d1 = session.take_and_acknowledge_delta().expect("light delta");
        let mut mirror = wire::Mirror::default();
        mirror.apply(&d1);
        let card = find_by_test_id(&mirror, "card");
        let toggle = find_by_test_id(&mirror, "toggle");
        let bump = find_by_test_id(&mirror, "bump");

        let light_tail = mirror.gradients.as_ref().expect("light EXGR tail");
        assert!(light_tail.whole);
        assert_eq!(light_tail.upserts.len(), 1);
        assert_eq!(light_tail.upserts[0].node, card);
        assert_eq!(
            light_tail.upserts[0].stops,
            vec![(0.0, 0xFFFF_0000), (1.0, 0xFF00_00FF)]
        );

        // The solid fill and text change while the gradient stays the same.
        let bump_gen = mirror.nodes[&bump].generation;
        assert!(session.press(mirror.revision, bump, bump_gen, 16));
        let d_quiet = session.take_and_acknowledge_delta().expect("quiet delta");
        mirror.apply(&d_quiet);
        assert_eq!(mirror.nodes[&card].background, 0xFF44_5566);
        assert!(
            mirror.gradients.is_none(),
            "a solid fill change must not resend the gradient"
        );

        // Switching host appearance to dark re-resolves stops to the dark ramp.
        assert!(session.set_dark(true));
        let d_dark = session.take_and_acknowledge_delta().expect("dark delta");
        mirror.apply(&d_dark);
        let dark_tail = mirror.gradients.as_ref().expect("dark EXGR tail");
        assert!(dark_tail.whole);
        assert_eq!(dark_tail.upserts.len(), 1);
        assert_eq!(
            dark_tail.upserts[0].stops,
            vec![(0.0, 0xFF00_FF00), (1.0, 0xFFFF_FFFF)]
        );

        // Toggling to `none` emits an incremental removal and clears the live row.
        let toggle_gen = mirror.nodes[&toggle].generation;
        assert!(session.press(mirror.revision, toggle, toggle_gen, 32));
        let d_none = session.take_and_acknowledge_delta().expect("none delta");
        mirror.apply(&d_none);
        let rem_tail = mirror.gradients.as_ref().expect("removal EXGR tail");
        assert!(!rem_tail.whole);
        assert_eq!(rem_tail.removals, vec![card]);
        assert!(rem_tail.upserts.is_empty());

        // Toggling back re-emits the dark ramp incrementally.
        let toggle_gen2 = mirror.nodes[&toggle].generation;
        assert!(session.press(mirror.revision, toggle, toggle_gen2, 48));
        let d_back = session.take_and_acknowledge_delta().expect("restore delta");
        mirror.apply(&d_back);
        let restore_tail = mirror.gradients.as_ref().expect("restore EXGR tail");
        assert!(!restore_tail.whole);
        assert!(restore_tail.removals.is_empty());
        assert_eq!(restore_tail.upserts.len(), 1);
        assert_eq!(
            restore_tail.upserts[0].stops,
            vec![(0.0, 0xFF00_FF00), (1.0, 0xFFFF_FFFF)]
        );
    }

    #[cfg(exact_scene_admission)]
    #[test]
    fn subtree_color_scheme_resolves_and_invalidates_gradient_ramp() {
        let src = r##"component App:
  state forceDark = false
  action flip:
    forceDark = !forceDark
  view:
    column:
      button "Flip" testId="flip" press=flip
      column color-scheme=(forceDark ? "dark" : "light"):
        view testId="scoped" width=120 height=60 background-image="linear-gradient(to right, light-dark(#102030, #abcdef), light-dark(#405060, #123456))"
"##;
        let plan = contract::compile(src).expect("compile scoped gradient");
        let mut session = Session::boot(
            &plan.encode(),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .expect("boot");
        let d1 = session.take_and_acknowledge_delta().expect("initial delta");
        let mut mirror = wire::Mirror::default();
        mirror.apply(&d1);
        let scoped = find_by_test_id(&mirror, "scoped");
        let flip = find_by_test_id(&mirror, "flip");
        assert_eq!(
            mirror.gradients.as_ref().unwrap().upserts[0].stops,
            vec![(0.0, 0xFF10_2030), (1.0, 0xFF40_5060)]
        );

        let flip_gen = mirror.nodes[&flip].generation;
        assert!(session.press(mirror.revision, flip, flip_gen, 16));
        let d2 = session.take_and_acknowledge_delta().expect("flip delta");
        mirror.apply(&d2);
        let tail = mirror
            .gradients
            .as_ref()
            .expect("subtree color-scheme flip must re-emit EXGR row");
        assert!(!tail.whole);
        assert_eq!(tail.upserts.len(), 1);
        assert_eq!(tail.upserts[0].node, scoped);
        assert_eq!(
            tail.upserts[0].stops,
            vec![(0.0, 0xFFAB_CDEF), (1.0, 0xFF12_3456)]
        );
    }

    #[test]
    fn decode_gradient_tail_rejects_malformed_payloads() {
        let valid = {
            let mut b = Vec::new();
            b.extend_from_slice(&GRADIENT_TAIL_MAGIC.to_le_bytes());
            b.push(1); // whole
            b.extend_from_slice(&0u32.to_le_bytes()); // removals
            b.extend_from_slice(&1u32.to_le_bytes()); // upserts
            b.extend_from_slice(&7u32.to_le_bytes()); // node
            for v in [0.0f32, 0.0, 1.0, 1.0] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            b.push(2); // stop count
            b.extend_from_slice(&0.0f32.to_le_bytes());
            b.extend_from_slice(&0xFFFF_0000u32.to_le_bytes());
            b.extend_from_slice(&1.0f32.to_le_bytes());
            b.extend_from_slice(&0xFF00_00FFu32.to_le_bytes());
            b
        };
        let (decoded, consumed) = decode_gradient_tail_prefix(&valid).expect("valid payload");
        assert_eq!(consumed, valid.len());
        assert_eq!(decoded.upserts.len(), 1);

        // Truncated
        assert!(decode_gradient_tail(&valid[..valid.len() - 1]).is_none());
        // Bad magic
        let mut bad_magic = valid.clone();
        bad_magic[0] ^= 0xFF;
        assert!(decode_gradient_tail(&bad_magic).is_none());
        // Unknown flags
        let mut bad_flags = valid.clone();
        bad_flags[4] = 2;
        assert!(decode_gradient_tail(&bad_flags).is_none());
        // Stop count < 2
        let mut one_stop = valid.clone();
        one_stop[33] = 1;
        assert!(decode_gradient_tail(&one_stop).is_none());
        // Stop count > 16
        let mut too_many = valid.clone();
        too_many[33] = 17;
        assert!(decode_gradient_tail(&too_many).is_none());
        // Non-finite endpoint
        let mut nan_coord = valid.clone();
        nan_coord[17..21].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode_gradient_tail(&nan_coord).is_none());
        // Out-of-order stop positions (0.8 then 0.2)
        let mut reversed = valid.clone();
        reversed[34..38].copy_from_slice(&0.8f32.to_le_bytes());
        reversed[42..46].copy_from_slice(&0.2f32.to_le_bytes());
        assert!(decode_gradient_tail(&reversed).is_none());
        // Out-of-range stop position (1.5)
        let mut out_of_range = valid.clone();
        out_of_range[42..46].copy_from_slice(&1.5f32.to_le_bytes());
        assert!(decode_gradient_tail(&out_of_range).is_none());
    }
}
