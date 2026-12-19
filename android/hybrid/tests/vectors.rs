//! Integration & P9 opt-in tests for inline `<svg>` vector rendering on Android hybrid
//! (`exact-vector` `vectors.bin`, `EXVC` delta wire tail, `plan_uses_vectors`, and stub isolation).

mod wire;

#[cfg(exact_vectors)]
mod vector_tests {
    use exact_android::vectors::{decode_vector_tail, VECTOR_TAIL_MAGIC};
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, Viewport};

    fn viewport() -> Viewport {
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        }
    }

    const SVG_APP: &str = r##"
component App
  state tint = "#64748b"
  state showIcon = true
  action toggleColor
    tint = "#2563eb"
  action toggleIcon
    showIcon = !showIcon
  view
    column width="100%" height="100%"
      if showIcon
        svg width=24 height=24 viewBox="0 0 24 24" color=tint
          path d="M4 12 L20 12" stroke="currentColor" stroke-width=2
      button press=toggleColor
        text "Color"
      button press=toggleIcon
        text "Toggle"
"##;

    fn extract_exvc(delta: &[u8]) -> Option<exact_android::vectors::VectorTail> {
        let magic = VECTOR_TAIL_MAGIC.to_le_bytes();
        let pos = delta.windows(4).rposition(|w| w == magic)?;
        decode_vector_tail(&delta[pos..])
    }

    fn find_button(session: &Session, label: &str) -> (u32, u32) {
        for id in session.snapshot().all_reading_order() {
            if let Some(item) = session.snapshot().item(id) {
                for &child in &item.children {
                    if let Some((_, t)) = session.snapshot().row::<exact_scene::Text>(child) {
                        if t == label {
                            return (id, item.node.generation);
                        }
                    }
                }
            }
        }
        panic!("button `{label}` not found");
    }

    #[test]
    fn svg_name_changes_reach_the_same_image_without_new_paint_rows() {
        let source = r#"component App:
  state label = "Food"
  action change:
    label = (label == "Food" ? "Lunch" : "")
  view:
    column:
      svg width=30 height=30 aria-label=label:
        circle cx=15 cy=15 r=10
      button "Change" press=change
"#;
        let plan = contract::compile(source).unwrap();
        let mut session = Session::boot(
            &plan.encode(),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut scene = super::wire::Mirror::default();
        let first = session.take_and_acknowledge_delta().unwrap();
        scene.apply(&first);
        let svg = extract_exvc(&first).unwrap().upserts[0].node;
        let (button, generation) = find_button(&session, "Change");
        let image = exact_android::wire_role(exact_scene::Role::Image);
        assert_eq!(scene.nodes[&svg].role, image);
        assert_eq!(scene.nodes[&svg].label, "Food");
        for (time, name, role) in [
            (16, "Lunch", image),
            (32, "", exact_android::wire_role(exact_scene::Role::None)),
        ] {
            assert!(session.press(scene.revision, button, generation, time));
            let delta = session
                .take_and_acknowledge_delta()
                .expect("SVG name change");
            assert!(extract_exvc(&delta).is_none());
            scene.apply(&delta);
            assert_eq!(scene.nodes[&svg].role, role);
            assert_eq!(scene.nodes[&svg].label, name);
        }
    }

    #[test]
    fn inline_svg_emits_exvc_tail_updates_dynamic_color_and_retires_cleanly() {
        let plan_bytes = contract::compile(SVG_APP)
            .expect("compile svg contract")
            .encode();
        let decoded = exact_plan::Plan::decode(&plan_bytes).unwrap();
        assert!(
            exact_core_link::plan_uses_vectors(&decoded),
            "plan with inline <svg> must report plan_uses_vectors == true"
        );
        let baked = exact_vector::bake_android(&decoded).expect("bake vectors.bin");
        assert!(
            baked.len() >= 12,
            "baked vectors.bin must hold header + record bytes"
        );
        let entry_count = u32::from_le_bytes(baked[0..4].try_into().unwrap());
        assert!(
            entry_count > 0,
            "baked vectors.bin must contain at least one vector record, got 0"
        );
        // Truncated EXVC frames must fail closed (return None).
        assert!(
            decode_vector_tail(&VECTOR_TAIL_MAGIC.to_le_bytes()).is_none(),
            "truncated EXVC header must return None"
        );

        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();

        let d1 = session
            .take_and_acknowledge_delta()
            .expect("initial whole delta");
        let tail1 = extract_exvc(&d1).expect("initial EXVC vector tail");
        assert!(tail1.whole);
        assert_eq!(tail1.upserts.len(), 1);
        let r1 = &tail1.upserts[0];
        assert_ne!(r1.flags & 2, 0, "explicit currentColor bit set");
        assert_eq!(r1.current_argb, 0xFF64_748B);
        let svg_id = r1.node;

        let (color_btn, color_gen) = find_button(&session, "Color");
        let rev = session.snapshot().header.revision;
        assert!(session.press(rev, color_btn, color_gen, 16));
        let d2 = session
            .take_and_acknowledge_delta()
            .expect("color toggle delta");
        let tail2 = extract_exvc(&d2).expect("incremental EXVC color update");
        assert!(!tail2.whole);
        assert_eq!(tail2.upserts.len(), 1);
        assert_eq!(tail2.upserts[0].node, svg_id);
        assert_eq!(tail2.upserts[0].current_argb, 0xFF25_63EB);

        let (toggle_btn, toggle_gen) = find_button(&session, "Toggle");
        let rev = session.snapshot().header.revision;
        assert!(session.press(rev, toggle_btn, toggle_gen, 32));
        let d3 = session
            .take_and_acknowledge_delta()
            .expect("unmount svg delta");
        let tail3 = extract_exvc(&d3).expect("incremental EXVC removal");
        assert!(!tail3.whole);
        assert!(tail3.upserts.is_empty());
        assert_eq!(tail3.removals, vec![svg_id]);
    }
}

#[test]
fn non_vector_plan_has_plan_uses_vectors_false_and_stub_contracts_hold() {
    let plan = contract::compile("component App\n  view\n    text \"hello\"\n")
        .expect("compile plain contract");
    assert!(
        !exact_core_link::plan_uses_vectors(&plan),
        "non-vector plan must report plan_uses_vectors == false (P9)"
    );

    let encoded = plan.encode();
    let mut session = exact_android::Session::boot(
        &encoded,
        1,
        exact_engine_api::Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        exact_engine_api::SafeAreaInsets::default(),
        exact_android::FixedMeasure,
    )
    .unwrap();
    let delta = session.take_and_acknowledge_delta().expect("initial delta");
    assert!(
        !delta.windows(4).any(|w| w == 0x4558_5643u32.to_le_bytes()),
        "non-vector session must emit 0 EXVC tail bytes (P9)"
    );

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let stub = std::fs::read_to_string(
        root.join("app/src/main/java/exact/android/ExactVectorRendererStub.kt"),
    )
    .unwrap();
    let real = std::fs::read_to_string(
        root.join("app/src/main/java/exact/android/vectors/ExactVectorRenderer.kt"),
    )
    .unwrap();
    let build_sh = std::fs::read_to_string(root.join("build.sh")).unwrap();

    assert!(!stub.contains("vectors.bin"));
    assert!(!stub.contains("DashPathEffect"));
    assert!(real.contains("vectors.bin"));
    assert!(build_sh.contains("--has-vectors"));
    assert!(build_sh.contains("ExactVectorRendererStub.kt"));
    assert!(build_sh.contains("vectors/ExactVectorRenderer.kt"));
    assert!(build_sh.contains("--cfg exact_vectors"));
    assert!(build_sh.contains("bake-vectors"));
}

#[cfg(all(not(exact_core_product), not(exact_vectors)))]
#[test]
fn unlinked_vector_plan_fails_closed_without_exact_vectors_cfg() {
    let plan = contract::compile(
        "component App\n  view\n    svg width=24 height=24 viewBox=\"0 0 24 24\"\n      path d=\"M4 12 L20 12\"\n",
    )
    .expect("compile svg contract")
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
    .expect("svg plan must fail closed without --cfg exact_vectors");
    assert!(
        err.contains("exact_vectors"),
        "expected exact_vectors refusal, got: {err}"
    );
}
