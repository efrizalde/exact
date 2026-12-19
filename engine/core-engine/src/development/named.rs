//! Accessible names in authored tests.
use super::{CoreEngine, DataPath, EventKind};
use exact_scene::{state, Authored, Role};

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Read the scene's name even when a control is disabled or has no press action.
    pub fn control_name(&self, node: u32) -> Result<Option<String>, String> {
        let (session, producer) = self.read_scene()?;
        let scene = producer.snapshot();
        let hidden = std::iter::successors(Some(node), |&n| scene.parent(n))
            .filter_map(|n| scene.row::<Authored>(n))
            .any(|(role, _)| role.state & state::HIDDEN != 0);
        if hidden || scene.inert(node) || !scene.role(node).is_some_and(Role::control) {
            return Ok(None);
        }
        let reader = session.reader();
        let shown = crate::wake::Shown::new(session.open_modals().unwrap_or(&[]));
        let id = reader.resolve(node);
        let mount = id.and_then(|id| self.shown_mount(&reader, &shown, id));
        Ok(mount.and_then(|_| scene.name(node)))
    }

    /// The controls with this accessible name that a person could press now, in reading
    /// order. A control has a press of its own: the scene's pressable flag, or a press
    /// handler on a box whose role makes it a control. It is displayed on a visible route,
    /// as a wake holder must be, on the surface the open dialog and the menus leave, and
    /// outside what `inert` or a cover keeps from input. A disabled control is among them:
    /// the press on one is the engine's to refuse.
    pub fn named_controls(&self, name: &str) -> Result<Vec<u32>, String> {
        let (session, producer) = self.read_scene()?;
        let scene = producer.snapshot();
        let reader = session.reader();
        let shown = crate::wake::Shown::new(session.open_modals().unwrap_or(&[]));
        let order = scene.reading_order().into_iter();
        let named = order.filter_map(|node| {
            if name.is_empty() || scene.name(node)? != name || scene.inert(node) {
                return None;
            }
            let id = reader.resolve(node)?;
            let flags = scene.item(node)?.node.flags;
            let pressable = flags & exact_scene::flag::PRESSABLE != 0
                || session.handler(id, EventKind::Press).is_some();
            (pressable && self.shown_mount(&reader, &shown, id).is_some()).then_some(node)
        });
        Ok(named.collect())
    }
}
