use exact_plan::Value;

/// Recheck the mounted branch at action delivery. A queued release can outlive an id or style change.
pub(super) fn height_release_allowed<const DATA: bool, const SELECT: u32>(
    session: &exact_core_plan::Session<DATA, SELECT>,
    handle: exact_core::SlotId,
) -> bool {
    use exact_core::scene_delta::columns::Value;

    let reader = session.reader();
    let Some(row) = reader.get(handle) else {
        return false;
    };
    let columns = row.properties.carried();
    match columns
        .as_ref()
        .and_then(|c| c.get(exact_schema::PropId::HeightDragFor as u16))
    {
        None => true,
        Some(Value::Str(_)) => session.height_owner(handle).is_some(),
        _ => false,
    }
}

fn parse_n(s: &str, expected: usize) -> Option<Vec<f64>> {
    if s.len() > 256 {
        return None;
    }
    let mut out = Vec::with_capacity(expected);
    for part in s.split(',') {
        let v = part.parse::<f64>().ok()?;
        if !v.is_finite() {
            return None;
        }
        out.push(v);
    }
    (out.len() == expected).then_some(out)
}

pub(super) fn mouse(value: &str) -> Option<Value> {
    let [x, y, flags, detail] = parse_n(value, 4)?[..] else {
        return None;
    };
    if !(x as f32).is_finite()
        || !(y as f32).is_finite()
        || !(0.0..=15.0).contains(&flags)
        || flags.fract() != 0.0
        || detail < 1.0
        || detail != detail as u32 as f64
    {
        return None;
    }
    Some(exact_core_plan::mouse_record(flags as u8, x, y, detail))
}

/// The high and low words hold UTF-16 offsets into the observed text.
/// A selection change reports the source without writing to the field.
pub(super) fn field_selection(request: u64, value: &str) -> Option<Value> {
    let (start, end) = ((request >> 32) as u32, request as u32);
    let mut chars = value.chars();
    // Walk the prefix and range once. A cut through a surrogate pair underflows.
    for mut units in [start, end.checked_sub(start)?] {
        while units > 0 {
            units = units.checked_sub(chars.next()?.len_utf16() as u32)?;
        }
    }
    Some(Value::record(vec![
        Value::str(value),
        Value::Bool(false),
        Value::Number(f64::from(start)),
        Value::Number(f64::from(end)),
        Value::str("none"),
        Value::str(""),
        Value::Option(None),
        Value::Bool(false),
        Value::Bool(false),
    ]))
}

pub(super) fn parse_core_gesture_commit(
    kind: exact_scene::NativeEvent,
    value: &str,
) -> Option<(exact_plan::EventKind, Vec<Value>)> {
    use exact_scene::NativeEvent::*;
    let event = super::native_kind(kind)?;
    let pixel = |v: f64| (v as f32).is_finite();
    let args = match kind {
        SwipeRight | SwipeLeft | DoubleTap | LongPress | PanCancel if value.is_empty() => {
            Vec::new()
        }
        #[cfg(exact_host_appkit)]
        PointerDown | PointerMove | PointerUp => {
            let nums = parse_n(value, 7)?;
            let [x, y, client_x, client_y, pressure, buttons, flags] = nums[..] else {
                return None;
            };
            if !nums[..4].iter().copied().all(pixel)
                || !(0.0..=1.0).contains(&pressure)
                || !(0.0..=15.0).contains(&flags)
                || flags.fract() != 0.0
                || (buttons != 0.0 && buttons != 1.0)
            {
                return None;
            }
            let button = match kind {
                PointerDown if buttons == 1.0 => 0.0,
                PointerMove => -1.0,
                PointerUp if buttons == 0.0 => 0.0,
                _ => return None,
            };
            let modifier = |mask: u8| Value::Bool(flags as u8 & mask != 0);
            let record = Value::record(vec![
                Value::Number(x),
                Value::Number(y),
                Value::Number(button),
                Value::Number(buttons),
                Value::Number(pressure),
                Value::str("mouse"),
                Value::Number(1.0),
                Value::Number(client_x),
                Value::Number(client_y),
                modifier(1),
                modifier(2),
                modifier(4),
                modifier(8),
            ]);
            vec![record]
        }
        _ => {
            let count = match kind {
                Pan | PanRelease | DetentRelease | HeightRelease => 2,
                TransformGeometry => 4,
                TransformRelease => 6,
                _ => return None,
            };
            let nums = parse_n(value, count)?;
            let valid = match kind {
                Pan => nums.iter().copied().all(pixel),
                PanRelease => true,
                DetentRelease => pixel(nums[0]),
                HeightRelease => (0.0..=f32::MAX as f64).contains(&nums[0]),
                TransformGeometry => nums.iter().all(|&n| pixel(n) && n >= 0.0),
                TransformRelease => nums[..3].iter().copied().all(pixel) && nums[2] as f32 > 0.0,
                _ => unreachable!(),
            };
            if !valid {
                return None;
            }
            nums.into_iter().map(Value::Number).collect()
        }
    };
    Some((event, args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_scene::NativeEvent;

    #[test]
    fn press_records_require_four_modifier_bits_and_a_positive_click_count() {
        for value in ["", "1,2", "1,2,3", "1,2,3,4,5", "1,2,16,1", "1,2,0,0"] {
            assert!(mouse(value).is_none(), "{value}");
        }
        for invalid in ["-1", "1.5", "NaN", "1e80"] {
            assert!(mouse(&format!("1,2,{invalid},1")).is_none());
            assert!(mouse(&format!("1,2,0,{invalid}")).is_none());
        }
        assert!(mouse("1,NaN,0,1").is_none());
        assert!(mouse("1e80,2,1,1").is_none());
        assert_eq!(
            mouse("-17,2.5,6,2"),
            Some(exact_core_plan::mouse_record(6, -17., 2.5, 2.))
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
        let selection =
            |a: u32, b: u32| field_selection((u64::from(a) << 32) | u64::from(b), "A🌊Z");
        for (a, b) in [(0, 0), (1, 3), (3, 4), (0, 4), (4, 4)] {
            assert!(selection(a, b).is_some(), "{a}..{b}");
        }
        for (a, b) in [(0, 2), (2, 2), (2, 4), (3, 1), (0, 5), (4, u32::MAX)] {
            assert!(selection(a, b).is_none(), "{a}..{b}");
        }
        assert!(field_selection(0, "").is_some());
        assert!(field_selection(1, "").is_none());
    }
}
