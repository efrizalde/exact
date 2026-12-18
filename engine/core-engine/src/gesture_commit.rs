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
    let nums = parse_n(value, 3)?;
    let [x, y, flags] = nums[..] else { return None };
    if !(x as f32).is_finite()
        || !(y as f32).is_finite()
        || !(0.0..=15.0).contains(&flags)
        || flags.fract() != 0.0
    {
        return None;
    }
    Some(exact_core_plan::mouse_record(flags as u8, x, y))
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
    use exact_plan::EventKind;
    use exact_scene::NativeEvent;
    let pixel = |v: f64| v.is_finite() && (v as f32).is_finite();
    match kind {
        NativeEvent::SwipeRight => value
            .is_empty()
            .then(|| (EventKind::Swiperight, Vec::new())),
        NativeEvent::SwipeLeft => value.is_empty().then(|| (EventKind::Swipeleft, Vec::new())),
        NativeEvent::DoubleTap => value.is_empty().then(|| (EventKind::Dblclick, Vec::new())),
        NativeEvent::LongPress => value.is_empty().then(|| (EventKind::Longpress, Vec::new())),
        #[cfg(exact_host_appkit)]
        NativeEvent::PointerDown | NativeEvent::PointerMove | NativeEvent::PointerUp => {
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
            let (event, button) = match kind {
                NativeEvent::PointerDown if buttons == 1.0 => (EventKind::Pointerdown, 0.0),
                NativeEvent::PointerMove => (EventKind::Pointermove, -1.0),
                NativeEvent::PointerUp if buttons == 0.0 => (EventKind::Pointerup, 0.0),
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
            Some((event, vec![record]))
        }
        NativeEvent::PanCancel => value.is_empty().then(|| (EventKind::Pancancel, Vec::new())),
        NativeEvent::Pan | NativeEvent::PanRelease => {
            let nums = parse_n(value, 2)?;
            let event = if kind == NativeEvent::Pan {
                if !nums.iter().copied().all(pixel) {
                    return None;
                }
                EventKind::Pan
            } else {
                EventKind::Panrelease
            };
            Some((event, vec![Value::Number(nums[0]), Value::Number(nums[1])]))
        }
        NativeEvent::DetentRelease => {
            let nums = parse_n(value, 2)?;
            pixel(nums[0]).then(|| {
                (
                    EventKind::Detentrelease,
                    vec![Value::Number(nums[0]), Value::Number(nums[1])],
                )
            })
        }
        NativeEvent::HeightRelease => {
            let nums = parse_n(value, 2)?;
            (pixel(nums[0]) && nums[0] >= 0.0 && nums[0] <= f32::MAX as f64).then(|| {
                (
                    EventKind::Heightrelease,
                    vec![Value::Number(nums[0]), Value::Number(nums[1])],
                )
            })
        }
        NativeEvent::TransformGeometry => {
            let nums = parse_n(value, 4)?;
            nums.iter().all(|&n| pixel(n) && n >= 0.0).then(|| {
                (
                    EventKind::Transformgeometry,
                    nums.into_iter().map(Value::Number).collect(),
                )
            })
        }
        NativeEvent::TransformRelease => {
            let nums = parse_n(value, 6)?;
            (pixel(nums[0])
                && pixel(nums[1])
                && pixel(nums[2])
                && nums[2] > 0.0
                && (nums[2] as f32) > 0.0)
                .then(|| {
                    (
                        EventKind::Transformrelease,
                        nums.into_iter().map(Value::Number).collect(),
                    )
                })
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "gesture_commit_tests.rs"]
mod tests;
