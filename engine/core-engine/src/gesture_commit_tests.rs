use super::*;
use exact_scene::NativeEvent;

#[test]
fn press_records_preserve_coordinates_and_only_four_modifier_bits() {
    for value in [
        "", "1,2", "1,2,3,4", "1,2,-1", "1,2,16", "1,2,1.5", "1,NaN,0", "1e80,2,1",
    ] {
        assert!(mouse(value).is_none(), "{value}");
    }
    assert_eq!(
        mouse("-17,2.5,6"),
        Some(Value::record(vec![
            Value::Bool(false),
            Value::Bool(true),
            Value::Bool(true),
            Value::Bool(false),
            Value::Number(-17.),
            Value::Number(2.5),
        ]))
    );
}

#[test]
#[cfg(exact_host_appkit)]
fn pointer_records_refuse_invalid_edges_and_coordinates() {
    use NativeEvent::{PointerDown, PointerMove, PointerUp};
    for (kind, payload) in [
        (PointerDown, "3,4,5,6,0,0,0"),
        (PointerUp, "3,4,5,6,0,1,0"),
        (PointerMove, "NaN,4,5,6,0,1,0"),
        (PointerMove, "3,4,5,6,1.5,1,0"),
        (PointerMove, "3,4,5,6,0,1,16"),
    ] {
        assert!(parse_core_gesture_commit(kind, payload).is_none());
    }
    assert!(parse_core_gesture_commit(PointerMove, "-120,4,5,6,0.5,1,3").is_some());
}

#[test]
fn gesture_commit_core_parser_validates_domains_and_bounds() {
    assert_eq!(
        parse_core_gesture_commit(NativeEvent::TransformGeometry, "320,480,600,800"),
        Some((
            exact_plan::EventKind::Transformgeometry,
            [320., 480., 600., 800.].map(Value::Number).to_vec()
        ))
    );
    for invalid in ["0,-1,2,3", "1,2,3", "1,2,3,NaN", "1,2,3,4,5"] {
        assert_eq!(
            parse_core_gesture_commit(NativeEvent::TransformGeometry, invalid),
            None
        );
    }
    assert_eq!(
        parse_core_gesture_commit(NativeEvent::SwipeRight, ""),
        Some((exact_plan::EventKind::Swiperight, vec![]))
    );
    assert_eq!(
        parse_core_gesture_commit(NativeEvent::SwipeLeft, "extra"),
        None
    );
    assert_eq!(
        parse_core_gesture_commit(NativeEvent::DetentRelease, "-220,-12.5"),
        Some((
            exact_plan::EventKind::Detentrelease,
            vec![Value::Number(-220.0), Value::Number(-12.5)]
        ))
    );
    assert_eq!(
        parse_core_gesture_commit(NativeEvent::HeightRelease, "-1,0"),
        None
    );
    assert_eq!(
        parse_core_gesture_commit(NativeEvent::TransformRelease, "10,20,1.5,1,2,0.1"),
        Some((
            exact_plan::EventKind::Transformrelease,
            vec![
                Value::Number(10.0),
                Value::Number(20.0),
                Value::Number(1.5),
                Value::Number(1.0),
                Value::Number(2.0),
                Value::Number(0.1),
            ]
        ))
    );
    assert_eq!(
        parse_core_gesture_commit(NativeEvent::TransformRelease, "10,20,0,1,2,0.1"),
        None
    );
}

#[test]
fn field_selection_requires_ordered_utf16_boundaries() {
    let selection = |a: u32, b: u32| field_selection((u64::from(a) << 32) | u64::from(b), "A🌊Z");
    for (a, b) in [(0, 0), (1, 3), (3, 4), (0, 4), (4, 4)] {
        assert!(selection(a, b).is_some(), "{a}..{b}");
    }
    for (a, b) in [(0, 2), (2, 2), (2, 4), (3, 1), (0, 5), (4, u32::MAX)] {
        assert!(selection(a, b).is_none(), "{a}..{b}");
    }
    assert!(field_selection(0, "").is_some());
    assert!(field_selection(1, "").is_none());
}
