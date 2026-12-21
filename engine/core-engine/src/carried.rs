//! What each node carries, for a comparison with the current engine's properties.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
{
    /// The session's journal lines, for a comparison of what each engine journals.
    #[doc(hidden)]
    pub fn journal_lines(&self) -> Vec<String> {
        let session = self.session.as_ref();
        session.map_or(vec![], |session| session.journal().to_vec())
    }
    fn properties(&self, node: u32) -> Option<exact_core::scene_delta::Properties> {
        let reader = self.session.as_ref()?.reader();
        let id = self
            .view
            .numbers
            .id(node)
            .or_else(|| reader.resolve(node))?;
        Some(reader.get(id)?.properties)
    }

    /// The retained strings of a published node, including absence, in field order.
    #[doc(hidden)]
    pub fn retained_strings(
        &self,
        node: u32,
        fields: &[exact_core::scene_delta::StringProperty],
    ) -> Result<Vec<Option<String>>, exact_core::CoreFault> {
        let props = self
            .properties(node)
            .ok_or(exact_core::CoreFault::StaleSlot)?;
        fields.iter().map(|&field| props.owned(field)).collect()
    }

    /// The carried columns of the node a host numbers `node`: each property ordinal and
    /// its value written as the kernel's property value of that kind is.
    #[doc(hidden)]
    pub fn carried(&self, node: u32) -> Vec<(u16, String)> {
        use exact_core::scene_delta::columns::Value;
        let Some(set) = self.properties(node).and_then(|props| props.carried()) else {
            return vec![];
        };
        let shown = |value: &Value| match value {
            Value::Str(s) => s.try_string().unwrap_or_default(),
            Value::Bool(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::Float(bits) => format!("{:?}", f64::from_bits(*bits)),
        };
        (set.rows().iter())
            .map(|(column, value)| (*column, shown(value)))
            .collect()
    }
}

/// One representation in an authored drag assertion (LLP 1263.003 D1).
#[cfg(all(feature = "development", not(exact_core_no_std)))]
pub enum Offered {
    /// A public text format or a local type and its exact data.
    Value(String, String),
    /// A bundled file path and its requested export name.
    File(String, String),
}

#[cfg(all(feature = "development", not(exact_core_no_std)))]
impl CoreEngine {
    /// Read the published properties without starting a lift or consulting a provider.
    pub fn offered(&self, node: u32) -> Result<Vec<Offered>, String> {
        let props = self
            .properties(node)
            .ok_or("drag source is no longer mounted")?;
        let Some(offer) = crate::transfer::offer(&props)? else {
            return Ok(Vec::new());
        };
        let [a, b, c, d, e] = [
            offer.plain_end,
            offer.html_end,
            offer.type_end,
            offer.data_end,
            offer.assets_end,
        ]
        .map(|n| n as usize);
        let text = &offer.payload;
        if offer.files {
            return Ok(text[d..e]
                .lines()
                .zip(text[e..].lines())
                .map(|(path, name)| Offered::File(path.into(), name.into()))
                .collect());
        }
        let mut result = Vec::new();
        for (kind, value) in [
            ("text/plain", &text[..a]),
            ("text/html", &text[a..b]),
            (&text[b..c], &text[c..d]),
        ] {
            if !kind.is_empty() && (!value.is_empty() || kind.starts_with("x-exact/")) {
                result.push(Offered::Value(kind.into(), value.into()));
            }
        }
        Ok(result)
    }
}

/// The native button's stacking policy is read only in a product with carried columns.
pub(super) fn button_policy(properties: &exact_core::scene_delta::Properties) -> bool {
    use exact_core::scene_delta::columns::Value;
    use exact_core_plan::vocab::PropId;
    let Some(set) = properties.carried() else {
        return false;
    };
    let Some(Value::Str(style)) = set.get(PropId::ButtonStyle as u16) else {
        return false;
    };
    let disabled = matches!(set.get(PropId::Disabled as u16), Some(Value::Bool(true)));
    style.with_str(|word| exact_schema::paint_order::button_policy(word, disabled))
}

/// An HTML rule is a native separator in an AppKit menu (LLP 1253.001 D1).
#[cfg(exact_native)]
pub(super) fn separator_role(
    kind: exact_scene::Kind,
    properties: &exact_core::scene_delta::Properties,
) -> Option<u32> {
    use exact_core::scene_delta::StringProperty;
    (cfg!(exact_host_appkit)
        && kind == exact_scene::Kind::Box
        && properties
            .string(StringProperty::SemanticTag)
            .is_some_and(|tag| tag == "hr"))
    .then_some(exact_scene::Role::Separator as u32)
}

/// Carried video media state for `<video>` nodes (`LLP 1042`).
#[cfg(exact_native)]
pub(super) struct VideoRow {
    pub(super) flags: u32,
    pub(super) src: String,
}

/// Read `<video>` playback attributes from carried columns (skipping `<audio>` nodes).
#[cfg(exact_native)]
pub(super) fn video_props(properties: &exact_core::scene_delta::Properties) -> Option<VideoRow> {
    use exact_core::scene_delta::{columns::Value, StringProperty};
    use exact_core_plan::vocab::PropId;
    if properties
        .owned(StringProperty::SemanticTag)
        .ok()
        .flatten()
        .as_deref()
        == Some("audio")
    {
        return None;
    }
    let set = properties.carried()?;
    let src = match set.get(PropId::Src as u16) {
        Some(Value::Str(s)) => s.try_string().ok()?,
        _ => String::new(),
    };
    let is_url = src.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    });
    let has_other_scheme = !is_url
        && src.split_once(':').is_some_and(|(scheme, _)| {
            !scheme.is_empty()
                && !scheme.contains('/')
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        });
    let bundled = !src.is_empty() && !is_url && !has_other_scheme;
    let flags = video_flags(set.as_ref(), bundled);
    Some(VideoRow { flags, src })
}

#[cfg(any(test, exact_native))]
fn video_flags(set: &dyn exact_core::scene_delta::columns::Set, bundled: bool) -> u32 {
    use exact_core::scene_delta::columns::Value;
    use exact_core_plan::vocab::PropId;
    let flag = |id: PropId, bit: u32| -> u32 {
        if matches!(set.get(id as u16), Some(Value::Bool(true))) {
            bit
        } else {
            0
        }
    };
    let paused = match set.get(PropId::Paused as u16) {
        Some(Value::Bool(v)) => *v,
        _ => match set.get(PropId::Autoplay as u16) {
            Some(Value::Bool(v)) => !*v,
            // Match HTML <video> default: paused unless playback is requested via `paused=false` or `autoplay=true`.
            _ => true,
        },
    };
    u32::from(paused)
        | flag(PropId::Loop, 1 << 1)
        | flag(PropId::Muted, 1 << 2)
        | flag(PropId::Playsinline, 1 << 3)
        | (u32::from(bundled) << 4)
        | flag(PropId::Controls, 1 << 5)
}

#[cfg(test)]
mod video_tests;

#[cfg(exact_native)]
const ARRANGEMENTS: bool = cfg!(any(not(exact_core_product), exact_arrangement));

#[cfg(exact_native)]
pub(super) fn controller_child(scene: &exact_scene::Snapshot, node: u32) -> bool {
    if node == 0 {
        return false;
    }
    if ARRANGEMENTS
        && scene.parent(node).is_some_and(|id| {
            scene
                .row::<exact_scene::NativeViewData>(id)
                .is_some_and(|(_, payload)| payload.starts_with("arranged-panes\0"))
                && scene.item(id).is_some_and(|item| {
                    item.children.len() == 2
                        && item.children.iter().all(|&child| {
                            scene.item(child).is_some_and(|row| {
                                row.node.kind == exact_scene::Kind::Scroll as u32
                            })
                        })
                })
        })
    {
        return true;
    }
    scene
        .rows::<exact_scene::ChromeItem>()
        .values()
        .any(|(item, _)| item.results == node)
}

/// Read `<native-view>` module tag and serialized props JSON packed as `"{tag}\0{props_json}"` (`LLP 1024`).
#[cfg(exact_native)]
pub(super) fn native_view_payload(
    kind: exact_scene::Kind,
    properties: &exact_core::scene_delta::Properties,
) -> Option<String> {
    use exact_core::scene_delta::columns::Value;
    use exact_core_plan::vocab::PropId;
    if kind != exact_scene::Kind::NativeView {
        if !ARRANGEMENTS || kind != exact_scene::Kind::Box {
            return None;
        }
        let set = properties.carried()?;
        let Some(Value::Str(hatch)) = set.get(PropId::Hatch as u16) else {
            return None;
        };
        if *hatch != "arranged-panes" {
            return None;
        }
        let Some(Value::Str(data)) = set.get(PropId::Dataset as u16) else {
            return None;
        };
        return data.with_str(|dataset| {
            exact_core_plan::presentation::pane_layout(dataset)?;
            Some(format!("arranged-panes\0{dataset}"))
        });
    }
    let set = properties.carried()?;
    let tag = match set.get(PropId::NativeViewModuleName as u16) {
        Some(Value::Str(s)) => s.try_string().ok()?,
        _ => return None,
    };
    if tag.is_empty() {
        return None;
    }
    let props = match set.get(PropId::NativeViewProps as u16) {
        Some(Value::Str(s)) => s.try_string().ok().unwrap_or_else(|| "{}".into()),
        _ => "{}".into(),
    };
    let mut payload = String::with_capacity(tag.len() + 1 + props.len());
    payload.push_str(&tag);
    payload.push('\0');
    payload.push_str(&props);
    Some(payload)
}

/// Parse the wire keyboard record (`chord[\ncode\nrepeat[\nisComposing]]`).
#[cfg(exact_native)]
pub(super) fn parse_keyboard_event(payload: &str) -> Option<(String, exact_plan::Value)> {
    use exact_plan::Value;
    let mut lines = payload.split('\n');
    let chord = lines.next()?;
    let (mut shift, mut ctrl, mut alt, mut meta) = (false, false, false, false);
    let mut rest = chord;
    while let Some((name, key)) = rest.split_once('+').filter(|(_, key)| !key.is_empty()) {
        match name {
            "Shift" => shift = true,
            "Control" => ctrl = true,
            "Alt" => alt = true,
            "Meta" => meta = true,
            _ => break,
        }
        rest = key;
    }
    if rest.is_empty() {
        return None;
    }
    let key = rest.to_owned();
    let (mut code, mut repeat, mut is_composing) = (String::new(), false, false);
    if let Some(c) = lines.next() {
        if !c.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        code = c.to_owned();
        let flag = |line: Option<&str>| match line? {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
        repeat = flag(lines.next())?;
        if let Some(comp) = lines.next() {
            is_composing = flag(Some(comp))?;
        }
        if lines.next().is_some() {
            return None;
        }
    }
    let record = Value::record(vec![
        Value::str(&key),
        Value::Bool(shift),
        Value::Bool(ctrl),
        Value::Bool(alt),
        Value::Bool(meta),
        Value::str(&code),
        Value::Bool(repeat),
        Value::Bool(is_composing),
    ]);
    Some((key, record))
}

/// Carried material / Liquid Glass / native button-style state (`LLP 1053.000`, `LLP 1069.011`).
#[cfg(exact_native)]
pub(super) fn material_row(
    node: u32,
    kind: exact_scene::Kind,
    properties: &exact_core::scene_delta::Properties,
    computed_style: Option<&exact_core::style_ir::ComputedStyle>,
    glass_tint: Option<[u32; 2]>,
) -> Option<exact_scene::Material> {
    use exact_core::scene_delta::columns::Value;
    use exact_core::style_ir::{Display, FlexDirection, StyleValue};
    use exact_core_plan::vocab::PropId;
    let set = properties.carried();
    let material = set
        .as_ref()
        .and_then(|s| s.get(PropId::BackgroundMaterial as u16))
        .and_then(|v| match v {
            Value::Str(w) => w.with_str(|name| {
                if name.is_empty() || name == "none" {
                    None
                } else {
                    exact_schema::MATERIALS
                        .iter()
                        .position(|&m| m == name)
                        .map(|i| (i + 1) as u32)
                }
            }),
            _ => None,
        })
        .unwrap_or(0);
    let resolve_auto_gap = || -> f32 {
        let Some(style) = computed_style else {
            return 0.0;
        };
        let gap_px = |raw: StyleValue| -> f32 {
            let px = match raw {
                StyleValue::Length(units) => (units as f32) / 64.0,
                StyleValue::Points(bits) => f32::from_bits(bits),
                _ => 0.0,
            };
            if px.is_finite() {
                px.clamp(0.0, 10000.0)
            } else {
                0.0
            }
        };
        // LLP 1053.000.000.000 D2: flex selects main-axis gap (`gap[0]` is row-gap,
        // `gap[1]` is column-gap); grid selects `min(row-gap, column-gap)`; block and
        // other non-flex/non-grid displays select 0.
        match style.display {
            Display::Flex => match style.flex_direction {
                FlexDirection::Row | FlexDirection::RowReverse => gap_px(style.gap[1]),
                FlexDirection::Column | FlexDirection::ColumnReverse => gap_px(style.gap[0]),
            },
            Display::Grid => gap_px(style.gap[0]).min(gap_px(style.gap[1])),
            Display::Block | Display::None => 0.0,
        }
    };
    let (group, group_spacing) = match set.as_ref().and_then(|s| s.get(PropId::GlassGroup as u16)) {
        Some(Value::Float(bits)) => {
            let v = f64::from_bits(*bits);
            if !v.is_finite() {
                (0u32, 0.0f32)
            } else if v == -1.0 {
                (1u32, resolve_auto_gap())
            } else {
                (2u32, (v as f32).clamp(0.0, 10000.0))
            }
        }
        Some(Value::Int(v)) => {
            if *v == -1 {
                (1u32, resolve_auto_gap())
            } else {
                (2u32, (*v as f32).clamp(0.0, 10000.0))
            }
        }
        _ => (0u32, 0.0f32),
    };
    let button_style = if kind == exact_scene::Kind::Button {
        set.as_ref()
            .and_then(|s| s.get(PropId::ButtonStyle as u16))
            .and_then(|v| match v {
                Value::Str(w) => w.with_str(|name| {
                    exact_schema::BUTTON_STYLES
                        .iter()
                        .position(|&s| s == name)
                        .map(|i| (i + 1) as u32)
                }),
                _ => None,
            })
            .unwrap_or(0)
    } else {
        0
    };
    #[cfg(exact_button_metrics)]
    let control_size = computed_style.map_or(0, |s| s.button_configuration()[1]);
    #[cfg(not(exact_button_metrics))]
    let control_size = 0;
    let button_style = if control_size != 0 && button_style == 0 {
        1
    } else {
        button_style
    };
    // `-exact-glass-tint` and `glassInteractive` apply only while a glass material
    // (`glass` = 21, `glass-clear` = 22) or glass button style (`9..=12`) is active.
    let is_glass = matches!(material, 21 | 22) || matches!(button_style, 9..=12);
    let interactive = if is_glass {
        match set
            .as_ref()
            .and_then(|s| s.get(PropId::GlassInteractive as u16))
        {
            Some(Value::Bool(false)) => 1u32,
            Some(Value::Bool(true)) => 2u32,
            _ => 0u32,
        }
    } else {
        0u32
    };
    let (tinted, tint_light, tint_dark) = if is_glass {
        match glass_tint {
            Some([l, d]) => (1u32, l, d),
            None => (0u32, 0u32, 0u32),
        }
    } else {
        (0u32, 0u32, 0u32)
    };
    if material == 0 && group == 0 && button_style == 0 {
        return None;
    }
    Some(exact_scene::Material::new(
        node,
        material,
        group,
        group_spacing,
        interactive,
        tinted,
        tint_light,
        tint_dark,
        button_style,
        control_size,
    ))
}

/// All visible outer & `inset` `box-shadow` layers (1..=8) encoded via schema-generated `EXSH`
/// wire payload (`Table::BoxShadow`, `LLP 1258.003` D2, `P11`).
#[cfg(exact_native)]
pub(super) fn box_shadow_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) -> Option<(exact_scene::BoxShadow, String)> {
    let paint = paint?;
    let layers = paint
        .owned_shadows
        .as_ref()
        .map_or(paint.shadows, |list| list.layers());
    let mut out = Vec::new();
    for layer in layers.iter().take(exact_scene::shadow::SHADOW_MAX_LAYERS) {
        let [light, dark] = match layer.colour {
            exact_core_plan::paint::ShadowColour::Fixed(c) => [c, c],
            exact_core_plan::paint::ShadowColour::Pair(pair) => pair,
        };
        if (light | dark) & 0xff == 0 {
            continue;
        }
        let [x, y, blur, spread] = layer.geometry.map(f32::from_bits);
        out.push(exact_scene::shadow::ShadowLayer {
            inset: layer.inset,
            offset_x: if x.is_finite() { x } else { 0.0 },
            offset_y: if y.is_finite() { y } else { 0.0 },
            blur: if blur.is_finite() { blur.max(0.0) } else { 0.0 },
            spread: if spread.is_finite() { spread } else { 0.0 },
            light_rgba: light,
            dark_rgba: dark,
        });
    }
    if out.is_empty() {
        return None;
    }
    let wire = exact_scene::shadow::encode_base64_wire(&out).ok()?;
    Some((exact_scene::BoxShadow::new(node), wire))
}

/// Sanitize a range value using the HTML `input type="range"` algorithm (`kernel/style/src/control.rs`).
#[cfg(any(exact_native, feature = "form-controls"))]
pub(super) fn range_bounds_from_props(
    properties: &exact_core::scene_delta::Properties,
) -> (f64, f64, Option<f64>) {
    use exact_core::scene_delta::columns::Value;
    use exact_core_plan::vocab::PropId;
    let read_str = |id: PropId| -> Option<String> {
        let set = properties.carried()?;
        match set.get(id as u16)? {
            Value::Str(s) => s.try_string().ok(),
            Value::Int(n) => Some(n.to_string()),
            Value::Float(bits) => {
                let n = f64::from_bits(*bits);
                n.is_finite().then(|| format!("{n}"))
            }
            _ => None,
        }
    };
    let num = |s: Option<String>| -> Option<f64> {
        s.and_then(|t| t.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite())
    };
    let min = num(read_str(PropId::Min)).unwrap_or(0.0);
    let max = num(read_str(PropId::Max)).unwrap_or(100.0).max(min);
    let step_raw = read_str(PropId::Step);
    let step = match step_raw.as_deref().map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("any") => None,
        _ => Some(num(step_raw).filter(|n| *n > 0.0).unwrap_or(1.0)),
    };
    (min, max, step)
}

#[cfg(any(exact_native, feature = "form-controls"))]
pub(super) fn sanitize_range_value(min: f64, max: f64, step: Option<f64>, value: f64) -> f64 {
    let clamped = value.clamp(min, max);
    let Some(step) = step else {
        return clamped;
    };
    #[cfg(not(exact_core_no_std))]
    let floor = |x: f64| x.floor();
    #[cfg(exact_core_no_std)]
    let floor = |x: f64| libm::floor(x);
    #[cfg(not(exact_core_no_std))]
    let round = |x: f64| x.round();
    #[cfg(exact_core_no_std)]
    let round = |x: f64| libm::round(x);
    let mut snapped = min + floor((clamped - min) / step + 0.5) * step;
    if snapped > max {
        snapped -= step;
    }
    let tidy = round(snapped * 1e9) / 1e9;
    tidy.clamp(min, max)
}

/// Shared form-control row and authored state for native controls
/// (`LLP 1258.001` D1, `P11`). Emits nothing for unpresented `Radio`.
#[cfg(exact_native)]
pub(super) fn form_control_row(
    node: u32,
    kind: exact_scene::Kind,
    properties: &exact_core::scene_delta::Properties,
    authored_state: &mut (u32, u32),
) -> Option<exact_scene::FormControl> {
    match kind {
        exact_scene::Kind::Checkbox | exact_scene::Kind::Switch => {
            let crate::forms::FormState::Toggle {
                checked,
                mixed: indeterminate,
            } = crate::forms::FormState::read(kind, properties)?
            else {
                return None;
            };
            if checked {
                authored_state.0 |= exact_scene::state::CHECKED;
            }
            let flags = u32::from(checked) | (u32::from(indeterminate) << 1);
            Some(exact_scene::FormControl::new(
                node, flags, 0.0, 0.0, 1.0, 1.0,
            ))
        }
        #[cfg(any(not(exact_core_product), exact_file_input))]
        exact_scene::Kind::File => {
            let multiple = properties.flag(exact_schema::PropId::Multiple as u16) == Some(true);
            Some(exact_scene::FormControl::new(
                node,
                u32::from(multiple) << 5,
                0.,
                0.,
                0.,
                0.,
            ))
        }
        #[cfg(any(not(exact_core_product), exact_date_input))]
        exact_scene::Kind::Date | exact_scene::Kind::Time => {
            use exact_core::scene_delta::columns::Value;
            use exact_core_plan::vocab::PropId;
            let set = properties.carried()?;
            let bound = |id: PropId| {
                let Value::Str(text) = set.get(id as u16)? else {
                    return None;
                };
                if kind == exact_scene::Kind::Time {
                    return text.with_str(exact_core_plan::clock_minutes).map(f32::from);
                }
                text.with_str(exact_stdlib::time::iso_day)
                    .map(|day| day as f32)
            };
            let (min, max) = (bound(PropId::Min), bound(PropId::Max));
            let flags = (u32::from(min.is_some()) << 3) | (u32::from(max.is_some()) << 4);
            (flags != 0).then(|| {
                exact_scene::FormControl::new(
                    node,
                    flags,
                    0.0,
                    min.unwrap_or_default(),
                    max.unwrap_or_default(),
                    0.0,
                )
            })
        }
        exact_scene::Kind::Range => {
            let crate::forms::FormState::Range {
                value: shown,
                min,
                max,
                step,
            } = crate::forms::FormState::read(kind, properties)?
            else {
                return None;
            };
            let span = (max - min).max(0.0);
            if span > 0.0 {
                let frac = ((shown - min) / span).clamp(0.0, 1.0);
                authored_state.0 |= exact_scene::state::VALUED;
                authored_state.1 = (frac * 1e6 + 0.5) as u32;
            }
            let flags = 1u32 << 2; // bit 2 = has_range_bounds
            Some(exact_scene::FormControl::new(
                node,
                flags,
                shown as f32,
                min as f32,
                max as f32,
                step.unwrap_or(0.0) as f32,
            ))
        }
        _ => None,
    }
}

/// Carried `PropId::AccessibilityKeyShortcuts` string (`Table::Shortcut`, `LLP 1258.001` D2).
#[cfg(exact_native)]
pub(super) fn shortcut_prop(properties: &exact_core::scene_delta::Properties) -> Option<String> {
    use exact_core::scene_delta::columns::Value;
    use exact_core_plan::vocab::PropId;
    match properties
        .carried()?
        .get(PropId::AccessibilityKeyShortcuts as u16)
    {
        Some(Value::Str(s)) => s.try_string().ok().filter(|v| !v.trim().is_empty()),
        _ => None,
    }
}

#[cfg(exact_native)]
pub(super) fn uses_reorder(uses: &exact_core_plan::Counts) -> bool {
    uses.contains_key("handlers.event.reorderdrop")
        || uses.contains_key("prop.reorderFor")
        || uses.contains_key("prop.reorderGroup")
}

#[cfg(exact_native)]
impl<const SELECT: u32> crate::publication::Sites<SELECT> {
    /// Refresh rows exist only for scrollers with an authored pull handler or spinner state.
    pub(super) fn publish_refresh(
        &self,
        sides: &mut exact_scene::Sides,
        node: u32,
        kind: exact_scene::Kind,
        declaration: u32,
        properties: &exact_core::scene_delta::Properties,
    ) {
        if !self.refresh || kind != exact_scene::Kind::Scroll {
            return;
        }
        let has_handler = declaration != exact_core_plan::lists::VIEW
            && self
                .plan
                .node(exact_plan::NodesId(declaration))
                .handlers
                .iter()
                .any(|id| self.plan.handler(id).event == exact_plan::EventKind::Refresh);
        let carried = properties.carried();
        let refreshing_prop = carried
            .as_ref()
            .and_then(|set| set.get(exact_core_plan::vocab::PropId::Refreshing as u16));
        if !has_handler && refreshing_prop.is_none() {
            return;
        }
        let refreshing = matches!(
            refreshing_prop,
            Some(exact_core::scene_delta::columns::Value::Bool(true))
        );
        let flags = u32::from(refreshing) | (u32::from(has_handler) << 1);
        crate::publication::side(sides, exact_scene::Refresh::new(node, flags));
    }
}

/// An identity transform still needs a row when it carries a presentation policy.
#[cfg(exact_native)]
pub(super) fn transform_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
    policy: exact_core_plan::presentation::Presentation,
) -> Option<exact_scene::Transform> {
    let scale = paint
        .and_then(|p| p.scale)
        .filter(|n| n.is_finite())
        .unwrap_or(1.0);
    let [mut tx, mut ty] = paint.and_then(|p| p.translate).unwrap_or_default();
    let mut policy = policy;
    if let Some(paint) = paint {
        // Keep the same policy and keys. The next change starts at the model
        // value reached during direct manipulation, including a reversal.
        if paint.skip_transition[0] {
            policy.timing = Default::default();
            policy.background = Default::default();
            policy.rotate = Default::default();
        }
        if let Some(duration) = paint.layout_duration {
            policy.layout.duration = duration;
        }
        if paint.skip_transition[1] {
            policy.layout = Default::default();
        }
    }
    if let Some([x, y]) = paint.and_then(|p| p.scale_origin) {
        // Scaling around P with a centre-anchored layer adds (P - centre) * (1 - scale).
        tx += x * (1. - scale);
        ty += y * (1. - scale);
        // Recomputing the pivot on resize is not a translate transition.
        policy.transitions &= !4;
        if policy.transitions & 1 != 0 {
            policy.transitions |= 32;
        }
    }
    let [tx_pct, ty_pct] = paint
        .and_then(|p| p.translate_percent)
        .unwrap_or([0.0, 0.0]);
    let tz = paint.and_then(|p| p.translate_z).unwrap_or(0.0);
    let clean = |v: f32| if v.is_finite() { v } else { 0.0 };
    let (tx, ty, tx_pct, ty_pct, tz) = (
        clean(tx),
        clean(ty),
        clean(tx_pct),
        clean(ty_pct),
        clean(tz),
    );
    let ([axis_x, axis_y, axis_z], angle) = paint
        .and_then(|p| p.rotation)
        .map(exact_core_plan::paint::Rotation::transform)
        .unwrap_or(exact_core_plan::paint::IDENTITY_ROTATION);
    if tx == 0.0
        && ty == 0.0
        && tx_pct == 0.0
        && ty_pct == 0.0
        && tz == 0.0
        && scale == 1.0
        && angle == 0.
        && !policy.styled()
    {
        return None;
    }
    Some(exact_scene::Transform::new(
        node,
        tx,
        ty,
        tx_pct,
        ty_pct,
        tz,
        scale,
        angle,
        axis_x,
        axis_y,
        axis_z,
        policy.continuous.into(),
        policy.touch,
        policy.transitions,
        policy.timing[0],
        policy.timing[1],
        policy.timing[2],
        policy.timing[3],
        policy.layout,
        policy.rotate,
        policy.background,
    ))
}

/// Only non-default styles or hidden edges need a presenter (LLP 1172.002 E7).
#[cfg(exact_native)]
pub(super) fn scroll_edge_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) -> Option<exact_scene::ScrollEdge> {
    let paint = paint?;
    let (effect, soft, hard) =
        exact_schema::ScrollEdgeEffect::unpack_style(paint.scroll_edge_effect);
    let hidden = u32::from(paint.scroll_edge_hidden);
    (effect | soft | hard | hidden != 0)
        .then(|| exact_scene::ScrollEdge::new(node, effect, soft, hard, hidden))
}

/// Tactile press feedback (`press_opacity`, `press_opacity_to`, `press_scale`,
/// `press_background_color`) projected onto `Table::PressFeedback`. Returns `None` when
/// every press property is absent or at its resting default.
#[cfg(exact_native)]
pub(super) fn press_feedback_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) -> Option<exact_scene::PressFeedback> {
    use exact_scene::motion::press_flag;
    let paint = paint?;
    let mut flags = 0u32;
    let opacity = if let Some(abs) = paint.press_opacity_to.filter(|v| v.is_finite()) {
        flags |= press_flag::HAS_OPACITY | press_flag::OPACITY_ABSOLUTE;
        abs.clamp(0.0, 1.0)
    } else if let Some(mul) = paint
        .press_opacity
        .filter(|v| exact_core_plan::paint::press_opacity_active(*v))
    {
        flags |= press_flag::HAS_OPACITY;
        mul.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let scale = if let Some(s) = paint
        .press_scale
        .filter(|v| exact_core_plan::paint::press_scale_active(*v))
    {
        flags |= press_flag::HAS_SCALE;
        s
    } else {
        1.0
    };
    let (bg_light, bg_dark) = if let Some([l, d]) = paint.press_background_color {
        flags |= press_flag::HAS_BG;
        (l, d)
    } else {
        (0, 0)
    };
    if flags == 0 {
        return None;
    }
    Some(exact_scene::PressFeedback::new(
        node, opacity, scale, bg_light, bg_dark, flags,
    ))
}

/// Resolved CSS keyframe animations (`animation` and `-exact-exit-animation`) projected onto
/// `Table::KeyframeAnim` via compact `EXKA` v1 base64 wire.
#[cfg(exact_native)]
pub(super) fn keyframe_anim_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) -> Result<Option<(exact_scene::KeyframeAnim, String)>, String> {
    use exact_core_plan::paint::{AnimEasing, AnimEntry};
    use exact_scene::motion::{anim_flag, encode_base64_wire, WireAnim, WireEasing, WireStop};
    let Some(paint) = paint else {
        return Ok(None);
    };
    let enter = paint
        .owned_enter_anims
        .as_ref()
        .map_or(paint.enter_anims, |l| l.entries());
    let exit = paint
        .owned_exit_anims
        .as_ref()
        .map_or(paint.exit_anims, |l| l.entries());
    if enter.is_empty() && exit.is_empty() {
        return Ok(None);
    }
    let map_easing = |e: AnimEasing| match e {
        AnimEasing::Linear => WireEasing::Linear,
        AnimEasing::Ease => WireEasing::Ease,
        AnimEasing::EaseIn => WireEasing::EaseIn,
        AnimEasing::EaseOut => WireEasing::EaseOut,
        AnimEasing::EaseInOut => WireEasing::EaseInOut,
        AnimEasing::CubicBezier(pts) => WireEasing::CubicBezier {
            x1: f32::from_bits(pts[0]),
            y1: f32::from_bits(pts[1]),
            x2: f32::from_bits(pts[2]),
            y2: f32::from_bits(pts[3]),
        },
    };
    let map_entries = |slice: &[AnimEntry]| -> Vec<WireAnim> {
        slice
            .iter()
            .map(|e| WireAnim {
                name: e.name.as_ref().into(),
                duration_ms: f32::from_bits(e.duration_ms),
                delay_ms: f32::from_bits(e.delay_ms),
                iterations: f32::from_bits(e.iterations),
                infinite: e.infinite,
                paused: e.paused,
                direction: e.direction,
                fill_mode: e.fill_mode,
                easing: map_easing(e.easing),
                stops: e
                    .stops
                    .iter()
                    .map(|s| WireStop {
                        offset: f32::from_bits(s.offset),
                        easing: s.easing.map(map_easing),
                        opacity: s.opacity.map(f32::from_bits),
                        translate: s.translate.map(|t| t.map(f32::from_bits)),
                        scale: s.scale.map(f32::from_bits),
                        rotate: s.rotate.map(f32::from_bits),
                        background: s.background,
                    })
                    .collect(),
            })
            .collect()
    };
    let enter_wire = map_entries(enter);
    let exit_wire = map_entries(exit);
    let flags = (if !enter_wire.is_empty() {
        anim_flag::HAS_ENTER
    } else {
        0
    }) | (if !exit_wire.is_empty() {
        anim_flag::HAS_EXIT
    } else {
        0
    });
    let wire = encode_base64_wire(&enter_wire, &exit_wire)
        .map_err(|e| format!("node {node} keyframe animation wire encoding failed: {e}"))?;
    Ok(Some((exact_scene::KeyframeAnim::new(node, flags), wire)))
}

/// Remove a single `(table, key)` entry from a `Sides` container.
pub(super) fn remove_table_key(sides: &mut exact_scene::Sides, table: u32, key: u64) {
    struct RemoveKey<'a>(&'a mut exact_scene::Sides, u32, u64);
    impl exact_scene::Visit for RemoveKey<'_> {
        fn side<R: exact_scene::Side>(&mut self) {
            if R::TABLE as u32 == self.1 {
                R::of_mut(self.0).remove(&self.2);
            }
        }
    }
    exact_scene::each_side(&mut RemoveKey(sides, table, key));
}

/// Merge every row of `src` into `dst`.
pub(super) fn merge_sides(dst: &mut exact_scene::Sides, src: exact_scene::Sides) {
    struct Merge<'a>(&'a mut exact_scene::Sides, exact_scene::Sides);
    impl exact_scene::Visit for Merge<'_> {
        fn side<R: exact_scene::Side>(&mut self) {
            let rows = R::of_mut(&mut self.1);
            if rows.is_empty() {
                return;
            }
            let held = R::of_mut(self.0);
            if held.is_empty() {
                *held = core::mem::take(rows);
            } else {
                held.extend(core::mem::take(rows));
            }
        }
    }
    exact_scene::each_side(&mut Merge(dst, src));
}

/// Diff a single rebuilt node's side rows (`now`) against `held`, recording upserts in `rows`
/// and removals in `removals`. Drain the scratch rows used by an in-place edit. Structural
/// changes keep their rebuilt rows to install after validation. Count the tables compared.
pub(super) fn diff_node_sides(
    key: u64,
    keep_order: bool,
    held: &exact_scene::Sides,
    now: &mut exact_scene::Sides,
    drain: bool,
    rows: &mut exact_scene::Sides,
    removals: &mut Vec<exact_scene::Removal>,
) -> u64 {
    struct Changed<'a> {
        key: u64,
        keep_order: bool,
        held: &'a exact_scene::Sides,
        now: &'a mut exact_scene::Sides,
        drain: bool,
        rows: &'a mut exact_scene::Sides,
        removals: &'a mut Vec<exact_scene::Removal>,
        compared: u64,
    }
    impl exact_scene::Visit for Changed<'_> {
        fn side<R: exact_scene::Side>(&mut self) {
            if !R::BY_NODE {
                return;
            }
            let (held_map, now_map) = (R::of(self.held), R::of_mut(self.now));
            if held_map.is_empty() && now_map.is_empty() {
                return;
            }
            if self.keep_order && R::TABLE == exact_scene::Table::PaintOrder {
                if self.drain {
                    now_map.remove(&self.key);
                }
                return;
            }
            self.compared += 1;
            let held = held_map.get(&self.key);
            let now = if self.drain {
                now_map.remove(&self.key).map(alloc::borrow::Cow::Owned)
            } else {
                now_map.get(&self.key).map(alloc::borrow::Cow::Borrowed)
            };
            match (held, now) {
                (_, Some(row)) if held != Some(row.as_ref()) => {
                    R::of_mut(self.rows).insert(self.key, row.into_owned());
                }
                (Some(_), None) => self
                    .removals
                    .push(exact_scene::Removal::new(self.key, R::TABLE as u32)),
                _ => {}
            }
        }
    }
    let mut diff = Changed {
        key,
        keep_order,
        held,
        now,
        drain,
        rows,
        removals,
        compared: 0,
    };
    exact_scene::each_side(&mut diff);
    diff.compared
}

#[cfg(all(exact_native, exact_host_appkit))]
pub(super) fn uses_pointer(uses: &exact_core_plan::Counts) -> bool {
    [
        "style.cursor",
        "handlers.event.pointerdown",
        "handlers.event.pointermove",
        "handlers.event.pointerup",
    ]
    .iter()
    .any(|key| uses.contains_key(*key))
}

#[cfg(all(exact_native, exact_host_appkit))]
pub(super) fn keyboard_hints(
    carried: &dyn exact_core::scene_delta::columns::Set,
    node: u32,
    sides: &mut exact_scene::Sides,
) {
    use exact_core::scene_delta::columns::Value;
    use exact_core_plan::vocab::PropId;
    let (rank, explicit) = match carried.get(PropId::TabIndex as u16) {
        Some(Value::Int(rank)) => (*rank, 1),
        _ => (0, 0),
    };
    let retain = matches!(
        carried.get(PropId::RetainFocus as u16),
        Some(Value::Bool(true))
    );
    let activation = match carried.get(PropId::ReturnPresses as u16) {
        Some(Value::Str(policy)) => policy.with_str(|word| match word {
            "descendants" => 2,
            "none" => 1,
            _ => 0,
        }),
        _ => 0,
    };
    let flags = explicit | (u32::from(retain) << 1) | (activation << 2);
    if flags != 0 {
        crate::publication::side(sides, exact_scene::KeyboardHints::new(node, flags, rank));
    }
}

#[cfg(all(exact_native, exact_host_appkit))]
pub(super) fn pointer_target(
    plan: &exact_plan::Plan,
    site: exact_core_plan::Site,
    node: u32,
    sides: &mut exact_scene::Sides,
) {
    use exact_plan::{BindingKind, EventKind, NodesId, Opcode, StrId};
    if site.declaration == exact_core_plan::lists::VIEW {
        return;
    }
    let item = plan.node(NodesId(site.declaration));
    let (mut down, mut motion, mut up) = (0, 0, 0);
    for id in item.handlers.iter() {
        match plan.handler(id).event {
            EventKind::Pointerdown => down = 1,
            EventKind::Pointermove => motion = 1,
            EventKind::Pointerup => up = 1,
            _ => {}
        }
    }
    let cursor = item
        .bindings
        .iter()
        .find_map(|id| {
            let b = plan.binding(id);
            if b.kind != BindingKind::Style || b.id != exact_schema::StyleId::Cursor as u16 {
                return None;
            }
            exact_core_plan::direct(plan.code(b.expr), Opcode::Str).map(|i| plan.str(StrId(i)))
        })
        .unwrap_or("");
    if down | motion | up != 0 || !cursor.is_empty() {
        crate::publication::insert(
            sides,
            exact_scene::PointerTarget::new(node, down, motion, up),
            cursor.into(),
        );
    }
}

#[cfg(exact_mac_markdown)]
pub(crate) mod markdown;

#[cfg(not(exact_core_no_std))]
pub(super) fn markdown_text(text: &str) -> String {
    exact_markdown::pieces(text)
        .into_iter()
        .map(|p| p.text)
        .collect()
}

/// Styled spans of a Markdown source, as UTF-16 ranges into the
/// displayed text `markdown_text` returns (fork slice,
/// koko-windows-host): the scene text is flattened, so a host that
/// paints headings, quotes, strikethrough, inline code, bold,
/// italic, or links needs the spans carried beside it. Pieces
/// already combine nested styles, so a bold link in a heading is
/// one span with every flag and the heading's scale; neighbours
/// that paint alike merge, and two links merge only over the same
/// target.
#[cfg(not(exact_core_no_std))]
pub(super) fn markdown_spans(text: &str) -> Vec<crate::MarkdownSpan> {
    use exact_markdown::Role;
    let mut at = 0u32;
    let mut spans: Vec<crate::MarkdownSpan> = Vec::new();
    for piece in exact_markdown::pieces(text) {
        let len = piece.text.encode_utf16().count() as u32;
        // A link atom's destination rides its atom, not the piece.
        let href = if piece.href.is_empty() {
            piece.atom.as_ref().map_or("", |atom| atom.href.as_str())
        } else {
            &piece.href
        };
        let span = crate::MarkdownSpan {
            start: at,
            end: at + len,
            code: piece.inline_code,
            bold: piece.weight >= 600,
            italic: piece.italic,
            link: piece.role == Role::Link || !href.is_empty(),
            strike: piece.strike,
            mono: piece.mono,
            quote: piece.role == Role::Quote,
            marker: piece.role == Role::Marker,
            scale: piece.scale,
            href: href.into(),
        };
        at += len;
        let styled = span.code
            || span.bold
            || span.italic
            || span.link
            || span.strike
            || span.mono
            || span.quote
            || span.marker
            || span.scale != 1.;
        if len == 0 || !styled {
            continue;
        }
        match spans.last_mut() {
            Some(last)
                if last.end == span.start
                    && (
                        last.code,
                        last.bold,
                        last.italic,
                        last.link,
                        last.strike,
                        last.mono,
                        last.quote,
                        last.marker,
                        last.scale,
                        &*last.href,
                    ) == (
                        span.code,
                        span.bold,
                        span.italic,
                        span.link,
                        span.strike,
                        span.mono,
                        span.quote,
                        span.marker,
                        span.scale,
                        &*span.href,
                    ) =>
            {
                last.end = span.end;
            }
            _ => spans.push(span),
        }
    }
    spans
}

pub(super) fn markdown<const SELECT: u32>(
    properties: &exact_core::scene_delta::Properties,
) -> bool {
    use exact_core::scene_delta::columns::Value;
    if SELECT & exact_core_plan::CARRIED == 0 {
        return false;
    }
    properties
        .carried()
        .and_then(|set| match set.get(exact_schema::PropId::Markup as u16)? {
            Value::Str(s) => s.try_string().ok(),
            _ => None,
        })
        .is_some_and(|m| m.eq_ignore_ascii_case("markdown"))
}

/// Carried `PropId::Target` string on a link node (`LLP 1212.002` D3).
pub(super) fn target_prop(properties: &exact_core::scene_delta::Properties) -> Option<String> {
    use exact_core::scene_delta::columns::Value;
    use exact_core_plan::vocab::PropId;
    match properties.carried()?.get(PropId::Target as u16) {
        Some(Value::Str(s)) => s.try_string().ok(),
        #[cfg(all(exact_native, exact_host_appkit))]
        None if shortcut_prop(properties)
            .as_deref()
            .is_some_and(exact_core_plan::native_tables::appkit_settings_shortcut) =>
        {
            Some("settings".into())
        }
        _ => None,
    }
}

pub(super) fn control_is(
    properties: Option<&exact_core::scene_delta::Properties>,
    fallback: Option<&str>,
    kind: &str,
) -> bool {
    use exact_core::scene_delta::columns::Value;
    let set = properties.and_then(|p| p.carried());
    match set
        .as_ref()
        .and_then(|s| s.get(exact_core_plan::vocab::PropId::Type as u16))
    {
        Some(Value::Str(s)) => s.with_str(|value| value.eq_ignore_ascii_case(kind)),
        _ => fallback.is_some_and(|value| value.eq_ignore_ascii_case(kind)),
    }
}

#[cfg(not(exact_core_no_std))]
pub(super) fn dialog_command_of<const DATA: bool, const SELECT: u32>(
    session: &exact_core_plan::Session<DATA, SELECT>,
    id: exact_core::SlotId,
) -> Option<(String, String)> {
    let set = session.reader().get(id)?.properties.carried()?;
    let cmd = match set.get(exact_core_plan::vocab::PropId::Command as u16) {
        Some(exact_core::scene_delta::columns::Value::Str(s)) => s.try_string().ok()?,
        _ => return None,
    };
    let target = match set.get(exact_core_plan::vocab::PropId::Commandfor as u16) {
        Some(exact_core::scene_delta::columns::Value::Str(s)) => s.try_string().ok()?,
        _ => return None,
    };
    (!cmd.is_empty() && !target.is_empty()).then_some((cmd, target))
}

#[cfg(not(exact_core_no_std))]
pub(super) fn run_dialog_command_button<const DATA: bool, const SELECT: u32>(
    session: &mut exact_core_plan::Session<DATA, SELECT>,
    command: &str,
    target_id: &str,
) -> exact_engine_api::Verdict {
    let reader = session.reader();
    let mut found = false;
    for i in 0..reader.len() {
        if let Some(row) = reader.node_at(i) {
            if row
                .properties
                .string(exact_core::scene_delta::StringProperty::Id)
                .is_some_and(|id| id == target_id)
            {
                found = true;
                break;
            }
        }
    }
    if !found {
        return exact_engine_api::Verdict::CommitRefused;
    }
    match command {
        "show-modal" => {
            session.open_modal(target_id);
            exact_engine_api::Verdict::Accepted
        }
        "close" | "request-close" => {
            session.close_modal(target_id);
            exact_engine_api::Verdict::Accepted
        }
        _ => exact_engine_api::Verdict::CommitRefused,
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
{
    /// Where the node a host numbers `node` comes from in the plan, for a comparison that
    /// holds two engines' nodes to one place: the declaration that made it and, for a node
    /// a region mounted, its row's key, which is its address in the region's render. A
    /// generic method no product calls, so no product holds it.
    #[doc(hidden)]
    pub fn place(&self, node: u32) -> Option<(u32, Option<String>)> {
        let session = self.session.as_ref()?;
        let id = self
            .view
            .numbers
            .id(node)
            .or_else(|| session.reader().resolve(node))?;
        let core = session.core();
        let (_, site) = self.view.sites.site(core, id)?;
        let key = core.repeated_row(id).and_then(|row| match row.key(0) {
            Some(exact_core::keyed::Scalar::Utf8(key)) => Some(key.clone()),
            _ => None,
        });
        Some((site.declaration, key))
    }

    /// Each node of `nodes` that a windowed list owns as a row holder or a gap, as the
    /// core itself holds it: `(node, list, Ok(row))` for a holder and `(node, list, Err(gap))`
    /// for a gap numbered from one. Generic, so no product compiles or links it.
    #[doc(hidden)]
    pub fn windowed_children(&self, nodes: &[u32]) -> Vec<(u32, u32, Result<String, usize>)> {
        let Some(core) = self.session.as_ref().map(|s| s.core()) else {
            return Vec::new();
        };
        let reader = core.reader();
        nodes
            .iter()
            .filter_map(|&node| {
                let id = self.view.numbers.id(node)?;
                let (_, site) = self.view.sites.site(core, id)?;
                if site.declaration != exact_core_plan::lists::VIEW {
                    return None;
                }
                let parent = reader.get(id)?.layout?.parent?;
                let list = self.view.numbers.held(parent)?;
                let key = match core.repeated_row(id)?.key(0)? {
                    exact_core::keyed::Scalar::Utf8(key) => key,
                    _ => return None,
                };
                if let Some(row) = key.strip_prefix("row/") {
                    Some((node, list, Ok(row.to_owned())))
                } else if let Some(gap) = key.strip_prefix("gap/") {
                    let ordinal = gap.parse::<usize>().ok()? + 1;
                    Some((node, list, Err(ordinal)))
                } else {
                    None
                }
            })
            .collect()
    }
}

#[cfg(any(exact_canvas_images, not(exact_core_no_std)))]
pub(crate) fn image_edges(
    row: &exact_core::scene_delta::TextNode,
) -> Result<u32, exact_core::CoreFault> {
    use exact_core::scene_delta::columns::Value;
    let Some(set) = row.properties.carried() else {
        return Ok(0);
    };
    let Some(Value::Str(text)) = set.get(exact_core_plan::vocab::PropId::SafeAreaExtend as u16)
    else {
        return Ok(0);
    };
    let direction = if row
        .layout
        .is_some_and(|l| l.direction == exact_core_plan::Direction::Rtl)
    {
        exact_schema::Direction::Rtl
    } else {
        exact_schema::Direction::Ltr
    };
    Ok(direction
        .image_edges(&text.try_string()?)
        .unwrap_or_default())
}

/// Returns `true` when carried `PropId::Loading` is `"lazy"` (case-insensitive).
#[cfg_attr(not(any(exact_canvas_images, feature = "ssr")), allow(dead_code))]
pub(crate) fn image_is_lazy(props: &exact_core::scene_delta::Properties) -> bool {
    props.carried().is_some_and(|set| {
        matches!(
            set.get(exact_core_plan::vocab::PropId::Loading as u16),
            Some(exact_core::scene_delta::columns::Value::Str(text))
                if text.try_string().is_ok_and(|s| s.eq_ignore_ascii_case("lazy"))
        )
    })
}

/// Computes the scaled `fraction * 1e6` state word for `Kind::Progress` nodes.
pub(crate) fn progress_valued_state(
    props: &exact_core::scene_delta::Properties,
) -> Result<Option<u32>, exact_core::CoreFault> {
    let Some(value) = props.owned(exact_core::scene_delta::StringProperty::Value)? else {
        return Ok(None);
    };
    let value = value.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    let max = props
        .carried()
        .and_then(
            |set| match set.get(exact_core_plan::vocab::PropId::Max as u16) {
                Some(exact_core::scene_delta::columns::Value::Str(text)) => text
                    .try_string()
                    .ok()
                    .and_then(|t| t.trim().parse::<f32>().ok().filter(|v| v.is_finite())),
                _ => None,
            },
        )
        .filter(|m| *m > 0.)
        .unwrap_or(1.);
    let fraction = value.unwrap_or(0.).clamp(0., max) / max;
    Ok(Some((f64::from(fraction * 1e6) + 0.5) as u32))
}

/// Remove every side row keyed by `node`, in each table the scene declares for this target.
pub(super) fn remove_rows(sides: &mut exact_scene::Sides, node: u32) {
    struct Remove<'s>(&'s mut exact_scene::Sides, u64);
    impl exact_scene::Visit for Remove<'_> {
        fn side<R: exact_scene::Side>(&mut self) {
            if R::BY_NODE {
                R::of_mut(self.0).remove(&self.1);
            }
        }
    }
    exact_scene::each_side(&mut Remove(sides, u64::from(node)));
}

#[cfg(all(test, exact_native))]
mod material_tests;

pub(super) fn display_fields(
    row: &exact_core::scene_delta::TextNode,
    kind: exact_scene::Kind,
) -> Result<exact_core::scene_delta::DisplayFields, exact_core::CoreFault> {
    use exact_core::scene_delta::StringProperty;
    use exact_scene::Kind;
    let mut fields = row.display_fields(
        kind == Kind::Text,
        matches!(kind, Kind::Field | Kind::Select)
            || (cfg!(all(
                exact_native,
                any(not(exact_core_product), exact_date_input)
            )) && matches!(kind, Kind::Date | Kind::Time)),
    )?;
    #[cfg(all(exact_native, any(not(exact_core_product), exact_file_input)))]
    if kind == Kind::File {
        if let Some(exact_core::scene_delta::columns::Value::Str(accept)) = row
            .properties
            .carried()
            .as_ref()
            .and_then(|set| set.get(exact_core_plan::vocab::PropId::Accept as u16))
        {
            fields.text = Some(accept.try_string()?);
        }
    }
    if kind == Kind::Text
        && fields.label.is_none()
        && row
            .properties
            .string(StringProperty::SemanticTag)
            .is_some_and(|tag| tag == "option")
    {
        fields.label = row.properties.owned(StringProperty::Value)?;
    }
    Ok(fields)
}
