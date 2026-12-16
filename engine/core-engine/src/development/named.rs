//! The controls an authored tap finds by accessible name.
use super::{CoreEngine, DataPath, EventKind};

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// The controls with this accessible name that a person could press now, in reading
    /// order. A control has a press of its own: the scene's pressable flag, or a press
    /// handler on a box whose role makes it a control. It is displayed on a visible route,
    /// as a wake holder must be, on the surface the open dialog and the menus leave, and
    /// outside what `inert` or a cover keeps from input. A disabled control is among them:
    /// the press on one is the engine's to refuse.
    pub fn named_controls(&self, name: &str) -> Result<Vec<u32>, String> {
        let (Some(tables), Some(session)) = (self.walk()?, &self.session) else {
            return Err("open the app before pressing a control by its name".into());
        };
        let mut producer = exact_scene::Producer::new(1, 1)?;
        producer.walked(tables)?;
        let scene = producer.snapshot();
        let reader = session.reader();
        let shown = crate::wake::Shown::new(session.open_modals().unwrap_or(&[]));
        let reached = |node: u32| {
            let Some(id) = reader.resolve(node) else {
                return false;
            };
            let flags = scene.item(node).map_or(0, |item| item.node.flags);
            let pressable = flags & exact_scene::flag::PRESSABLE != 0
                || session.handler(id, EventKind::Press).is_some();
            let displayed = || self.judge_wake(&reader, &shown, id);
            pressable
                && !scene.inert(node)
                && displayed().is_some_and(|judged| judged.eligible)
                && self.on_open_surface(&reader, id)
        };
        let order = scene.reading_order().into_iter();
        // A control without a name has the empty one, which names no control.
        let named = order.filter(|&node| {
            !name.is_empty() && scene.name(node).as_deref() == Some(name) && reached(node)
        });
        Ok(named.collect())
    }
}
