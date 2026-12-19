//! Host snapshots use the order of actual parents, followed by related views.
use super::*;

const RELATIONS: [&str; 8] = [
    "",
    "presenter",
    "session",
    "root",
    "window",
    "tab-content",
    "window-content",
    "screen",
];
const KINDS: [&str; 4] = ["navigation", "tab", "split", "column"];

/// Physical left-to-right window frame and the view's own unconsumed insets.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NativeBand {
    pub relation: u32,
    pub kinds: u16,
    /// Zero when unmeasured, then unspecified, leading or trailing.
    pub vertical_bar_edge: u8,
    /// Zero when unmeasured, one when unavailable, two when available.
    pub sidebar_available: u8,
    pub available: u32,
    pub frame: [f32; 4],
    pub insets: [f32; 4],
    /// Only the allocation carries a keyboard. Zero is unreported, then resting,
    /// docked or floating. The rectangle is in allocation points before clipping.
    pub keyboard_kind: u8,
    /// UIKit tracks proximity and distance independently in physical edge order.
    pub keyboard_tracking: u8,
    pub keyboard_near: u8,
    pub keyboard_away: u8,
    pub keyboard_frame: [f32; 4],
    /// Unreported, clear, physical left or physical right on the allocation.
    pub bar_side: u32,
    pub bar_width: f32,
}

impl NativeBand {
    /// Physical left and right widths in layout units on a validated allocation.
    pub fn bar_widths(&self) -> Option<[i32; 2]> {
        let width = (f64::from(self.bar_width) * 64. + 0.5) as i32;
        match self.bar_side {
            1 => Some([0; 2]),
            2 => Some([width, 0]),
            3 => Some([0, width]),
            _ => None,
        }
    }

    pub fn valid_chain(entries: &[Self]) -> bool {
        let mut seen = 0u32;
        for (index, e) in entries.iter().enumerate() {
            if e.relation == 0 {
                if seen != 0 {
                    return false;
                }
            } else {
                if index == 0
                    || e.relation as usize >= RELATIONS.len()
                    || seen & (1 << e.relation) != 0
                {
                    return false;
                }
                seen |= 1 << e.relation;
            }
            let frame = e.keyboard_frame;
            let valid_keyboard = match e.keyboard_kind {
                0 | 1 => frame == [0.; 4],
                2 | 3 => frame.iter().all(|n| n.is_finite()) && frame[2] > 0. && frame[3] > 0.,
                _ => false,
            };
            let valid_tracking = match e.keyboard_tracking {
                0 => e.keyboard_near == 0 && e.keyboard_away == 0,
                1 => e.keyboard_kind != 0 && e.keyboard_near < 16 && e.keyboard_away < 16,
                _ => false,
            };
            let valid_bar = match e.bar_side {
                0 | 1 => e.bar_width == 0.,
                2 | 3 => {
                    e.bar_width.is_finite()
                        && e.bar_width > 0.
                        && e.bar_width * 64. < i32::MAX as f32
                }
                _ => false,
            };
            if !valid_bar
                || !valid_tracking
                || !valid_keyboard
                || e.available > 1
                || e.vertical_bar_edge > 3
                || e.sidebar_available > 2
                || ((e.bar_side != 0
                    || e.vertical_bar_edge != 0
                    || e.sidebar_available != 0
                    || e.keyboard_kind != 0)
                    && (index != 0 || e.available == 0))
                || e.kinds >= 1 << KINDS.len()
                || !e.frame.iter().all(|n| n.is_finite())
                || e.frame[2] < 0.
                || e.frame[3] < 0.
                || !e.insets.iter().all(|n| n.is_finite() && *n >= 0.)
            {
                return false;
            }
        }
        true
    }
}

fn unbounded(plan: &Plan, ty: TypesId) -> Option<TypesId> {
    let list = plan.type_(ty);
    if list.kind != TypeKind::List || plan.list_maximum(ty).is_some() {
        return None;
    }
    list.elem
}

fn entry(fields: Projection<'_>, ty: TypesId, index: usize, band: &NativeBand) -> Option<Value> {
    let plan = fields.plan;
    let numbered = band.relation == 0;
    record(plan, ty, |name, field| match name {
        "number" => fields.optional(field, numbered, |_| Some(Value::Number((index + 1) as f64))),
        "relation" => fields.optional(field, !numbered, |_| {
            Some(Value::str(RELATIONS.get(band.relation as usize)?))
        }),
        "kinds" => {
            if plan.type_(unbounded(plan, field)?).kind != TypeKind::String {
                return None;
            }
            Some(Value::list(
                KINDS
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| band.kinds & (1 << i) != 0)
                    .map(|(_, kind)| Value::str(kind))
                    .collect(),
            ))
        }
        "frame" | "insets" => fields.optional(field, band.available != 0, |inner| {
            let (names, values) = if name == "frame" {
                (["x", "y", "width", "height"], band.frame)
            } else {
                (["top", "right", "bottom", "left"], band.insets)
            };
            record(plan, inner, |key, _| {
                Some(Value::Number(f64::from(
                    values[names.iter().position(|&s| s == key)?],
                )))
            })
        }),
        _ => None,
    })
}

pub(super) fn project(fields: Projection<'_>, ty: TypesId, reading: &Reading) -> Option<Value> {
    let plan = fields.plan;
    let entries = reading.chain.as_deref();
    record(plan, ty, |name, field| match name {
        "available" => Some(Value::Bool(entries.is_some())),
        "generation" => Some(Value::Number(reading.generation as f64)),
        "entries" => fields.optional(field, entries.is_some(), |list| {
            let ty = unbounded(plan, list)?;
            if let Some(entries) = entries {
                return Some(Value::list(
                    entries
                        .iter()
                        .enumerate()
                        .map(|(i, e)| entry(fields, ty, i, e))
                        .collect::<Option<Vec<_>>>()?,
                ));
            }
            // Check every nested field at admission, including optional payloads.
            entry(
                fields,
                ty,
                0,
                &NativeBand {
                    available: 1,
                    ..Default::default()
                },
            )?;
            entry(
                fields,
                ty,
                1,
                &NativeBand {
                    relation: 2,
                    ..Default::default()
                },
            )?;
            Some(Value::list(Vec::new()))
        }),
        _ => None,
    })
}
