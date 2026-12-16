//! Zero-kernel static plan scanners and capability tables (LLP 1230 D2).
//!
//! Strictly zero `exact-kernel`, zero `taffy`, and zero `exact-runner` dependencies.

#![forbid(unsafe_code)]

pub mod activity;
pub mod canvas_performance;
pub mod delivery;
pub mod device;
pub mod page;
pub mod row_deps;
pub mod rows;
pub mod surface_record;
pub mod tools;
pub mod viewport;
pub mod viewport_reads;

/// Maximum timer fires allowed in one advance step before refusing as a runaway loop.
pub const TIMER_FIRE_LIMIT: usize = 4096;

/// Reserved MIDI resource source and schema field names.
pub mod midi {
    /// Reserved resource source name.
    pub const SOURCE: &str = "exactMIDI";
    /// Top-level fields on `exactMIDI`.
    pub const FIELDS: &[&str] = &["state", "inputs", "outputs", "sent"];
    /// Fields on each MIDI port record.
    pub const PORT_FIELDS: &[&str] = &["id", "name", "manufacturer", "state"];
    /// Fields on each sent MIDI message record.
    pub const SENT_FIELDS: &[&str] = &["output", "data", "timeStamp"];
}

/// Reserved transport resource source and schema field names.
pub mod transport {
    /// Reserved resource source name.
    pub const SOURCE: &str = "exactTransport";
    /// Top-level fields on `exactTransport`.
    pub const FIELDS: &[&str] = &["state", "reason", "bpm", "anchorAt", "anchorBeat", "clock"];
}

/// Screen orientation lock vocabulary (LLP 1133.029).
pub mod orientation {
    /// Every word the `orientationlock` attribute takes.
    pub const WORDS: [&str; 10] = [
        "portrait",
        "landscape",
        "portrait-primary",
        "portrait-secondary",
        "landscape-primary",
        "landscape-secondary",
        "natural",
        "any",
        "current",
        "none",
    ];
    /// The four orientations as bits, in `OrientationType` order.
    pub const ORIENTATIONS: [&str; 4] = [
        "portrait-primary",
        "portrait-secondary",
        "landscape-primary",
        "landscape-secondary",
    ];
    /// All four orientations (`any`).
    pub const ALL: u8 = 0b1111;
    /// The orientation bitmask a word names; `None` for `natural`, `current`, `none`, or unknown.
    pub fn types(word: &str) -> Option<u8> {
        Some(match word {
            "portrait" => 0b0011,
            "landscape" => 0b1100,
            "any" => ALL,
            _ => 1 << ORIENTATIONS.iter().position(|o| *o == word)?,
        })
    }
}

/// The press handler's router write-set fact for a node site, shared with web projection.
pub fn press_writes_router_at(plan: &exact_plan::Plan, site: exact_plan::NodesId) -> Option<bool> {
    let handler = plan
        .node(site)
        .handlers
        .iter()
        .map(|h| plan.handler(h))
        .find(|h| h.event == exact_plan::EventKind::Press)?;
    Some(plan.router.is_some_and(|slot| {
        plan.action(handler.action)
            .writes
            .iter()
            .any(|w| plan.write(w).slot == slot)
    }))
}

/// Whether any `Press` handler in `plan` writes to the plan's router slot.
pub fn press_writes_router(plan: &exact_plan::Plan) -> bool {
    let Some(router) = plan.router else {
        return false;
    };
    plan.handlers.iter().any(|handler| {
        handler.event == exact_plan::EventKind::Press
            && plan
                .action(handler.action)
                .writes
                .iter()
                .any(|w| plan.write(w).slot == router)
    })
}

/// `ty`'s zero (LLP 1054.000.002 D1): `0`, `""`, `false`, `()`, `none`, `[]`,
/// and a record's fields' zeros in order.
pub fn type_zero(plan: &exact_plan::Plan, ty: exact_plan::TypesId) -> Option<exact_plan::Value> {
    use exact_plan::{TypeKind, Value};
    let row = plan.types.get(ty.0 as usize)?;
    Some(match row.kind {
        TypeKind::Number => Value::Number(0.0),
        TypeKind::String => Value::str(
            row.fields
                .iter()
                .next()
                .map_or("", |f| plan.str(plan.field(f).name)),
        ),
        TypeKind::Bool => Value::Bool(false),
        TypeKind::Unit => Value::Unit,
        TypeKind::Option => Value::NONE,
        TypeKind::List => Value::list(Vec::new()),
        TypeKind::Record => Value::record(
            plan.fields
                .get(row.fields.start as usize..(row.fields.start + row.fields.len) as usize)?
                .iter()
                .map(|f| type_zero(plan, f.ty))
                .collect::<Option<Vec<_>>>()?,
        ),
    })
}

/// The declared stand-in, or the type's zero while an ordinary source waits.
pub fn resource_placeholder(
    plan: &exact_plan::Plan,
    row: &exact_plan::ResourcesRow,
    resources: &[Option<exact_plan::Value>],
    placeholder_row: bool,
) -> Option<exact_plan::Value> {
    match row.placeholder {
        Some(p) => resources.get(p.0 as usize).and_then(|v| v.clone()),
        None if row.placeholder_value.len > 0 => {
            exact_plan::Value::from_bytes(plan.bytes(row.placeholder_value)).ok()
        }
        None if placeholder_row => None,
        None => type_zero(plan, row.ty),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_plan_has_no_press_router_writes() {
        assert!(!press_writes_router(&exact_plan::Plan::default()));
        assert_eq!(TIMER_FIRE_LIMIT, 4096);
    }

    #[test]
    fn seeded_oversize_surface_record_message_names_limit() {
        let msg = surface_record::oversize(surface_record::MAX_BYTES + 1);
        assert!(msg.contains("16 MiB"), "{msg}");
    }
}
