//! Bind a height handle to the same mounted owner for layout and release.
use crate::{terminal_menus::Occurrence, CoreEngine, DataPath, TerminalCompanion};
use exact_core::SlotId;
use exact_scene::Snapshot;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub handle: Occurrence,
    pub owner: Occurrence,
    pub transition: Option<String>,
    slot: SlotId,
    handle_slot: SlotId,
    site: u32,
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub fn terminal_height_binding(
        &self,
        scene: &Snapshot,
        companion: &TerminalCompanion,
        node: u32,
        covered: impl Fn(u32) -> bool,
    ) -> Option<Binding> {
        let meta = companion.nodes.get(&node)?;
        if !meta.height_drag || meta.pointer_ignored || covered(node) {
            return None;
        }
        let handle = companion.mounted(scene, node)?;
        let session = self.session.as_ref()?;
        let reader = session.reader();
        let handle_slot = self.view.numbers.resolve(&reader, node)?;
        let site = self
            .view
            .sites
            .site(session.core(), handle_slot)?
            .1
            .declaration;
        let slot = session.height_owner(handle_slot)?;
        let owner_node = self.view.numbers.held(slot)?;
        let name = companion.nodes.get(&owner_node)?.id.as_deref()?;
        let owner = companion.resolve_id(scene, handle, name, |n| {
            covered(n)
                || !std::iter::successors(scene.parent(node), |&id| scene.parent(id))
                    .any(|id| id == n)
        })?;
        if owner.node != owner_node
            || session
                .handler(handle_slot, exact_plan::EventKind::Heightrelease)
                .is_none()
        {
            return None;
        }
        let root = self.view.sites.site(session.core(), slot)?.1.declaration;
        let transition = self
            .plan
            .node(exact_plan::NodesId(root))
            .bindings
            .iter()
            .find_map(|id| {
                let b = self.plan.binding(id);
                if b.kind != exact_plan::BindingKind::Style
                    || b.id != exact_schema::StyleId::Transition as u16
                {
                    return None;
                }
                let id =
                    exact_core_plan::direct(&self.plan.code_at(b.expr), exact_plan::Opcode::Str)?;
                Some(self.plan.str(exact_plan::StrId(id)).to_owned())
            });
        Some(Binding {
            handle,
            owner,
            slot,
            handle_slot,
            site,
            transition,
        })
    }

    pub fn terminal_sheet_goal(&self, b: &Binding) -> Option<f32> {
        use exact_core::style_ir::StyleValue;
        let session = self.session.as_ref()?;
        if session.height_owner(b.handle_slot)? != b.slot {
            return None;
        }
        let style = session.core().computed_style(b.slot)?;
        match style.height {
            StyleValue::Length(n) => Some(n as f32 / 64.),
            StyleValue::Points(n) => Some(f32::from_bits(n)),
            _ => None,
        }
    }

    pub fn terminal_sheet_layout(
        &mut self,
        b: &Binding,
        height: Option<f32>,
    ) -> Result<(), String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(());
        };
        if session.core().computed_style(b.slot).is_none() {
            return Ok(());
        }
        if height.is_some() && session.height_owner(b.handle_slot) != Some(b.slot) {
            return Ok(());
        }
        session
            .present_height(b.slot, height)
            .map_err(|e| format!("sheet layout failed: {e:?}"))?;
        self.view.status.changed(false);
        Ok(())
    }
}
