//! Shared drag representations and drop event values (LLP 1263.003).
#![cfg(any(exact_native, feature = "typed-drag", feature = "development"))]
use exact_core::scene_delta::{columns::Value, Properties};
use exact_schema::PropId;

#[cfg(any(exact_native, feature = "typed-drag"))]
pub(super) fn drop_policy(props: &Properties) -> Option<(String, String)> {
    let columns = props.carried()?;
    let Some(Value::Str(kind)) = columns.get(PropId::DropAccept as u16) else {
        return None;
    };
    let rejected = match columns.get(PropId::DropReject as u16) {
        Some(Value::Str(ids)) => ids.try_string().ok()?,
        None => String::new(),
        _ => return None,
    };
    Some((kind.try_string().ok()?, rejected))
}

// The four coordinates are in viewport and destination space respectively.
// Only the last field can contain arbitrary bytes of UTF-8, including newlines.
#[cfg(exact_native)]
pub(super) fn local_drop(
    props: &Properties,
    wire: &str,
    event: exact_plan::EventKind,
) -> Option<exact_plan::Value> {
    let mut fields = wire.splitn(6, '\n');
    let kind = fields.next()?;
    let mut coordinate = || fields.next()?.parse::<f64>().ok().filter(|v| v.is_finite());
    let (x, y, dx, dy) = (coordinate()?, coordinate()?, coordinate()?, coordinate()?);
    let data = fields.next()?;
    payload(props, kind, data, [x, y, dx, dy], event)
}

#[cfg(any(exact_native, feature = "typed-drag"))]
pub(super) fn accepts(accepted: &str, rejected: &str, kind: &str, data: &str) -> bool {
    if kind != accepted {
        return false;
    }
    if rejected.is_empty() {
        return true;
    }
    let id = exact_route::encode_uri_component(data);
    !rejected.split_terminator('\n').any(|item| item == id)
}

#[cfg(any(exact_native, feature = "typed-drag"))]
pub(super) fn payload(
    props: &Properties,
    kind: &str,
    data: &str,
    point: [f64; 4],
    event: exact_plan::EventKind,
) -> Option<exact_plan::Value> {
    use exact_plan::{EventKind, Value};
    if !kind.starts_with("x-exact/") || kind.len() == 8 || !point.into_iter().all(f64::is_finite) {
        return None;
    }
    let [x, y, dx, dy] = point.map(Value::Number);
    // A leave closes a preview even if the item just became ineligible.
    if event != EventKind::Dragleave {
        if let Some((accepted, rejected)) = drop_policy(props) {
            if !accepts(&accepted, &rejected, kind, data) {
                return None;
            }
        } else if event == EventKind::Drop {
            return None;
        }
    }
    let items = if event == EventKind::Drop {
        vec![Value::record(vec![
            Value::Number(0.),
            Value::str(kind),
            Value::str(data),
        ])]
    } else {
        Vec::new()
    };
    Some(Value::record(vec![
        dx,
        dy,
        Value::list(vec![]),
        Value::Bool(false),
        Value::Bool(false),
        Value::Bool(false),
        Value::Bool(false),
        x,
        y,
        Value::list(vec![Value::str(kind)]),
        Value::list(items),
    ]))
}

#[cfg(any(exact_native, feature = "typed-drag"))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiftStyle {
    pub shape: Option<(f32, f32)>,
    pub background: exact_core_plan::native_tables::LiftBackground,
}

#[cfg(any(exact_native, feature = "typed-drag"))]
pub(super) fn lift(props: &Properties) -> Option<LiftStyle> {
    use exact_core_plan::native_tables::LiftBackground;
    let columns = props.carried()?;
    let pixels = |key: PropId| match columns.get(key as u16) {
        Some(Value::Float(bits)) => Some(f64::from_bits(*bits) as f32),
        Some(Value::Int(value)) => Some(*value as f32),
        _ => None,
    };
    let shape = match (pixels(PropId::LiftInset), pixels(PropId::LiftRadius)) {
        (Some(i), Some(r)) if i.is_finite() && r.is_finite() && r >= 0. => Some((i, r)),
        _ => None,
    };
    let background = match columns.get(PropId::LiftBackground as u16) {
        Some(Value::Str(text)) => text.with_str(LiftBackground::parse).unwrap_or_default(),
        _ => LiftBackground::Auto,
    };
    Some(LiftStyle { shape, background })
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Offer {
    pub payload: String,
    pub plain_end: u32,
    pub html_end: u32,
    pub type_end: u32,
    pub data_end: u32,
    pub assets_end: u32,
    pub pictures: bool,
    pub files: bool,
}

pub(super) fn offer(props: &Properties) -> Result<Option<Offer>, String> {
    if props.flag(PropId::Draggable as u16) != Some(true) {
        return Ok(None);
    }
    let Some(columns) = props.carried() else {
        return Ok(None);
    };
    let mut payload = String::new();
    let mut append = |prop: PropId| {
        if let Some(Value::Str(text)) = columns.get(prop as u16) {
            text.with_str(|s| payload.push_str(s));
        }
        u32::try_from(payload.len()).map_err(|_| "link transfer exceeds scene capacity")
    };
    let plain_end = append(PropId::TransferText)?;
    let html_end = append(PropId::TransferHtml)?;
    let type_end = append(PropId::TransferType)?;
    let data_end = append(PropId::TransferData)?;
    let files = columns.get(PropId::TransferFiles as u16).is_some();
    // An empty picture list still constrains which images HTML may use.
    let pictures = columns.get(PropId::TransferPictures as u16).is_some();
    let assets_end = append(if files {
        PropId::TransferFiles
    } else {
        PropId::TransferPictures
    })?;
    if files {
        append(PropId::TransferNames)?;
        let assets = &payload[data_end as usize..assets_end as usize];
        let names = &payload[assets_end as usize..];
        if assets.is_empty() || assets.lines().count() != names.lines().count() {
            return Ok(None);
        }
    }
    Ok((html_end > 0 || files).then_some(Offer {
        payload,
        plain_end,
        html_end,
        type_end,
        data_end,
        assets_end,
        pictures,
        files,
    }))
}
