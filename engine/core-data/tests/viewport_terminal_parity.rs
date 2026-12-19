//! Regression and boundary parity tests for `viewport::project` and `terminal_surface::project`.
use exact_core::layout_seam::{SegmentRect, ViewportFold};
use exact_core_data::{terminal_surface, viewport};
use exact_plan::builder::PlanBuilder;
use exact_plan::{TypeKind, Value};

#[test]
fn viewport_project_covers_segments_preferences_overflow_fallback_and_refusals() {
    let mut b = PlanBuilder::new(0, 1);
    let num = b.primitive(TypeKind::Number);
    let bool_ty = b.primitive(TypeKind::Bool);
    let str_ty = b.primitive(TypeKind::String);
    let opt_num = b.option(num);
    let seg_ty = b.record(
        "Seg",
        &[("x", num), ("y", num), ("width", num), ("height", num)],
    );
    let segs_ty = b.list(seg_ty);
    let capped_segs_ty = b.list_with_maximum(seg_ty, std::num::NonZeroU32::new(1));
    let full_ty = b.record(
        "Viewport",
        &[
            ("width", num),
            ("height", num),
            ("devicePixelRatio", opt_num),
            ("keyboardHeight", num),
            ("safeAreaTop", num),
            ("safeAreaRight", num),
            ("safeAreaBottom", num),
            ("safeAreaLeft", num),
            ("screenReader", str_ty),
            ("prefersReducedMotion", bool_ty),
            ("prefersReducedTransparency", bool_ty),
            ("prefersContrast", str_ty),
            ("prefersColorScheme", str_ty),
            ("colorGamut", str_ty),
            ("dynamicRange", str_ty),
            ("displayMode", str_ty),
            ("arrangementAvailable", bool_ty),
            ("devicePosture", str_ty),
            ("horizontalViewportSegments", num),
            ("verticalViewportSegments", num),
            ("pointer", str_ty),
            ("hover", str_ty),
            ("update", str_ty),
            ("accessibilityTextSize", bool_ty),
            ("gpuTier", str_ty),
            ("segments", segs_ty),
        ],
    );
    let empty_ty = b.record("Empty", &[]);
    let capped_ty = b.record("Capped", &[("segments", capped_segs_ty)]);
    let bad_field_ty = b.record("BadField", &[("unknownField", num)]);
    let bad_type_ty = b.record("BadType", &[("width", str_ty)]);
    let wide_ty = b.record("WideViewport", &[("width", num); 28]);
    let plan = b.finish().expect("plan");

    for count in 0..=4u8 {
        let mut fold = ViewportFold::continuous();
        fold.posture = u8::from(count > 0);
        fold.cols = count.max(1);
        fold.rows = 1;
        fold.segment_count = count;
        for i in 0..usize::from(count) {
            fold.segments[i] = SegmentRect::new((i * 200) as f32, 0.0, 190.0, 800.0);
        }
        let sample = viewport::Sample {
            points: [800.0, 600.0],
            safe_area: [10.0, 20.0, 30.0, 40.0],
            keyboard_height: 250.0,
            preferences: 1 | 2 | (1 << 2) | 16 | (3 << 17) | (1 << 31),
            fold,
            ios_accessibility_text_size: Some(true),
        };
        let Value::Record(fields) = viewport::project(&plan, full_ty, &sample).unwrap() else {
            panic!("expected record");
        };
        assert_eq!(fields.len(), 26);
        assert_eq!(fields[0], Value::Number(800.0));
        assert_eq!(fields[8], Value::str("on"));
        assert_eq!(fields[9], Value::Bool(true));
        assert_eq!(fields[11], Value::str("more"));
        assert_eq!(fields[12], Value::str("dark"));
        assert_eq!(fields[16], Value::Bool(true));
        assert_eq!(
            fields[17],
            Value::str(if count > 0 { "folded" } else { "continuous" })
        );
        assert_eq!(fields[23], Value::Bool(true));
        let Value::List(segs) = &fields[25] else {
            panic!("expected segments list");
        };
        assert_eq!(segs.len(), usize::from(count));
        for (i, segment) in segs.iter().enumerate() {
            let expected = [i as f64 * 200., 0., 190., 800.].map(Value::Number);
            assert_eq!(segment, &Value::record(expected.to_vec()));
        }

        // Capped list (max = 1) must refuse count >= 2 and accept count <= 1.
        let capped = viewport::project(&plan, capped_ty, &sample);
        assert_eq!(capped.is_some(), count <= 1, "count={count}");
    }

    let base = viewport::Sample::from_points([320.0, 640.0]);
    assert_eq!(
        viewport::project(&plan, empty_ty, &base),
        Some(Value::record(vec![]))
    );
    let Value::Record(wide) = viewport::project(&plan, wide_ty, &base).unwrap() else {
        panic!("expected wide record");
    };
    assert_eq!(wide.len(), 28);
    assert!(wide.iter().all(|v| *v == Value::Number(320.0)));
    assert_eq!(viewport::project(&plan, bad_field_ty, &base), None);
    assert_eq!(viewport::project(&plan, bad_type_ty, &base), None);
    assert_eq!(viewport::project(&plan, num, &base), None);

    let nan_sample = viewport::Sample::from_points([f32::NAN, 640.0]);
    assert_eq!(viewport::project(&plan, full_ty, &nan_sample), None);
    let mut bad_segment = base;
    bad_segment.fold.segment_count = 1;
    bad_segment.fold.segments[0].width = f32::NAN;
    assert_eq!(viewport::project(&plan, full_ty, &bad_segment), None);
}

#[test]
fn terminal_surface_project_covers_inline_long_strings_fallback_and_refusals() {
    let mut b = PlanBuilder::new(0, 1);
    let num = b.primitive(TypeKind::Number);
    let str_ty = b.primitive(TypeKind::String);
    let full_ty = b.record(
        "Terminal",
        &[
            ("mode", str_ty),
            ("images", str_ty),
            ("colors", num),
            ("log", num),
            ("printed", str_ty),
            ("seq", num),
        ],
    );
    let wide_ty = b.record(
        "WideTerminal",
        &[
            ("mode", str_ty),
            ("images", str_ty),
            ("colors", num),
            ("log", num),
            ("printed", str_ty),
            ("seq", num),
            ("seq", num),
        ],
    );
    let bad_ty = b.record("BadTerminal", &[("unknown", num)]);
    let plan = b.finish().expect("plan");

    let long_printed = "long terminal output exceeding InlineStr::CAP (14 bytes)".to_owned();
    let sample = terminal_surface::Sample {
        mode: "inline".into(),
        images: "sixel".into(),
        colors: 255,
        log: 99,
        printed: long_printed.clone(),
        seq: 7,
    };
    let Value::Record(fields) = terminal_surface::project(&plan, full_ty, &sample).unwrap() else {
        panic!("expected record");
    };
    assert_eq!(
        fields.as_slice(),
        &[
            Value::str("inline"),
            Value::str("sixel"),
            Value::Number(255.0),
            Value::Number(99.0),
            Value::str(&long_printed),
            Value::Number(7.0),
        ]
    );
    let Value::Record(wide) = terminal_surface::project(&plan, wide_ty, &sample).unwrap() else {
        panic!("expected wide record");
    };
    assert_eq!(wide.len(), 7);
    assert_eq!(wide[6], Value::Number(7.0));
    assert_eq!(terminal_surface::project(&plan, bad_ty, &sample), None);
    assert_eq!(terminal_surface::project(&plan, str_ty, &sample), None);
}
