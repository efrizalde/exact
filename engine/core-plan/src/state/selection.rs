#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use exact_core::layout_seam::LayoutDriver;
use exact_plan::{Opcode, Plan};

pub(super) fn event_args(
    kind: exact_plan::EventKind,
    args: &[exact_plan::Value],
    remaining: usize,
) -> &[exact_plan::Value] {
    use exact_plan::EventKind::*;
    // Component arguments are bound first. Reorder always supplies item and neighbour.
    let count = match kind {
        Pointerdown | Pointermove | Pointerup if remaining == 0 => 0,
        #[cfg(exact_geometry_observers)]
        Resize | Intersect => remaining,
        Input | Change | Selectionchange => remaining,
        Reorderdrop => remaining.max(2),
        _ => args.len(),
    };
    &args[..args.len().min(count)]
}

pub fn direct(body: &[u8], load: Opcode) -> Option<u32> {
    let [op, a, b, c, d, ret] = *body else {
        return None;
    };
    (op == load as u8 && ret == Opcode::Return as u8).then(|| u32::from_le_bytes([a, b, c, d]))
}

fn session_tables(p: &Plan) -> bool {
    !p.regions.is_empty()
        || !p.component_defs.is_empty()
        || !p.component_uses.is_empty()
        || !p.slots.is_empty()
        || !p.resources.is_empty()
        || !p.actions.is_empty()
        || !p.derives.is_empty()
        || !p.timers.is_empty()
}

/// Admission and the link generator use the same proof. The only box
/// must be a text leaf with no authored style or changing content.
pub fn plain_text_root(p: &Plan) -> bool {
    use crate::vocab::{NodeType, PropId};
    if p.nodes.len() != 1 || session_tables(p) || p.router.is_some() {
        return false;
    }
    let root = p.node(exact_plan::NodesId(0));
    root.node_type == NodeType::Text as u8
        && root.handlers.is_empty()
        && root.bindings.len == 1
        && root.bindings.iter().all(|id| {
            let b = p.binding(id);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == PropId::Text as u16
                && direct(&p.code_at(b.expr), Opcode::Str).is_some()
        })
}

/// Whether a plan needs a session; `opcodes` is the links' admitted opcode names.
pub fn needs_session(p: &Plan, usage: &crate::Counts, opcodes: fn(&str) -> bool) -> bool {
    session_tables(p)
        || usage.keys().any(|key| match key.split_once('.') {
            Some(("prop", name)) => name != "text",
            Some(("opcode", name)) => !matches!(name, "Str" | "Number" | "Return") && opcodes(name),
            _ => false,
        })
}

/// Single-chain layout driver pipeline (`LLP 1236.000` D1): constructs or adopts the
/// driver once, attaches an optional Tier-2 shaper hook, then runs `grid -> math -> typography`
/// identically for generated Tier-1, generated Tier-2, dynamic Tier-1, dynamic Tier-2, and terminal.
pub(super) fn build_layout_driver(
    p: &Plan,
    links: crate::Links,
    override_driver: Option<Box<dyn LayoutDriver>>,
    #[cfg(exact_tier2_text)] shaper_hook: Option<exact_core::layout_seam::ShaperAttachHook>,
) -> Result<Option<Box<dyn LayoutDriver>>, String> {
    let mut driver = match (override_driver, links.layout) {
        (Some(d), _) => d,
        (None, Some(factory)) => factory(),
        (None, None) => return Ok(None),
    };
    #[cfg(exact_tier2_text)]
    if let Some(attach_shaper) = shaper_hook {
        driver = attach_shaper(driver)?;
    }
    if let Some(grid) = links.styles.and_then(|unit| unit.grid) {
        driver = (grid.configure)(p, driver)?;
    }
    if let Some(math) = links.styles.and_then(|unit| unit.math) {
        driver = math(driver)?;
    }
    if let Some(typography) = links
        .styles
        .and_then(|unit| unit.typography)
        .filter(|_| links.product.is_some() || crate::measures_typography(p))
    {
        driver = typography(driver)?;
    }
    Ok(Some(driver))
}
