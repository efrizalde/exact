//! What a development host reads on a [`Collecting`] engine, with no compiler: the inner
//! [`CoreEngine`] read without moving it, and the entries that take `&mut` on that engine,
//! none of which lends it to a closure. Each entry ends as [`Collecting`]'s own dispatch
//! ends a turn: it publishes what the turn left owed. Opening from an app compiled with its
//! source map, and what else needs the compiler, is the development package's
//! (`engine/origin/development`).

use super::*;
use exact_style_api::StyleTrace;

impl Collecting {
    /// The core engine this one runs, for read-only inspection; reading it moves nothing.
    pub fn engine(&self) -> &CoreEngine {
        &self.engine
    }

    #[cfg(all(feature = "development", not(exact_core_product)))]
    pub fn test_clock(&mut self, step: TestClock) -> Result<Option<TestClock>, String> {
        self.turn(|engine| engine.test_clock(step))
    }

    /// Take the displayed revision with its matching desktop metadata (LLP 1231.000 D10).
    pub fn take_revision_with_terminal(
        &mut self,
        previous: Option<&exact_core_engine::TerminalCompanion>,
    ) -> Result<Option<(Revision, exact_core_engine::TerminalCompanion)>, String> {
        self.engine.take_revision_with_terminal(previous)
    }

    /// Editor commands belong to the current collection, even when the scene is unchanged.
    pub fn take_editor_commands(&mut self) -> Vec<(String, exact_core_engine::EditorCommand)> {
        self.engine.take_editor_commands()
    }

    /// Has a committed action replaced the displayed modal scope?
    pub fn take_terminal_dialog_change(&mut self) -> bool {
        self.engine.take_terminal_dialog_change()
    }

    /// Close a presented dialog on a host that admits no Cancel or Close handlers.
    pub fn close_terminal_modal_silently(&mut self, id: &str) -> bool {
        let closed = self.engine.close_terminal_modal_silently(id);
        self.publish_owed();
        closed
    }

    pub fn take_delivery_check(&mut self) -> bool {
        self.engine.take_delivery_check()
    }

    pub fn delivery_checked(&mut self, status: u8, seq: u64, staged: bool) -> Verdict {
        self.dispatch(|engine| engine.delivery_checked(status, seq, staged))
    }

    /// Drain committed feedback from the collection's current engine.
    pub fn take_haptics(&mut self, emit: impl FnMut(u8)) {
        self.engine.take_haptics(emit);
    }

    /// Acknowledge a presented revision and return any pending imperative dialog commands
    /// (`showModal` / `close`), publishing any owed origin work afterwards.
    #[cfg(exact_native)]
    pub fn acknowledge_dialogs(
        &mut self,
        shown: exact_scene::Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        let out = self.engine.acknowledge_dialogs(shown);
        self.publish_owed();
        out
    }

    /// Record the host's currently presented modal dialog stack on the inner engine.
    #[cfg(exact_native)]
    pub fn set_presented_dialogs(&mut self, open: &[Node]) {
        self.engine.set_presented_dialogs(open);
    }

    /// Read the most recent native event decision (e.g. `request-close` / `preventDefault()`).
    #[cfg(exact_native)]
    pub fn native_decision(&self) -> exact_scene::NativeDecision {
        self.engine.native_decision()
    }

    /// Report host-decoded natural image sizes to the inner engine (`exact_origin_view_image_sizes`).
    #[cfg(exact_canvas_images)]
    pub fn image_sizes(&mut self, sizes: &[exact_image_api::ImageSize]) -> Verdict {
        let verdict = self.engine.image_sizes(sizes);
        if verdict == Verdict::Accepted {
            let _ = self.run();
        }
        self.publish_owed();
        verdict
    }

    #[cfg(feature = "development")]
    pub fn test_preference(&mut self, name: &str, value: &str) -> Verdict {
        self.dispatch(|engine| engine.test_preference(name, value))
    }

    /// Dispatch a development carrier's text as `CoreEngine::type_from_host` does, then
    /// publish what its turns left owed.
    pub fn type_from_host(&mut self, test_id: &str, text: String) -> Result<Option<bool>, Verdict> {
        self.dispatch(|engine| engine.type_from_host(test_id, text))
    }

    /// Deliver an ordinary reply as `CoreEngine::deliver_recorded` does, `admitted` seeing it
    /// at admission so the session's journal records it as an ordinary session's does,
    /// then publish what its turn left owed. A refused reply publishes nothing.
    pub fn deliver_recorded(
        &mut self,
        capability: &Capability,
        reply: Reply,
        admitted: impl FnOnce(&Reply),
    ) -> Result<Verdict, Verdict> {
        self.admit(capability)?;
        let before = self.engine.next_turn_index();
        let delivered = match capability {
            Capability::Engine(capability) => {
                self.engine.deliver_recorded(capability, reply, admitted)
            }
            Capability::Source(capability) => self.admit_served(capability).map(|()| {
                admitted(&reply);
                self.deliver_served(capability, reply)
            }),
        };
        if matches!(capability, Capability::Engine(_)) {
            self.after_turns(before);
        }
        self.publish_owed();
        delivered
    }

    /// The style trace `trace` reads on the core engine this one runs, of `property` on
    /// `node` from the selection table `table`, then what it left owed. `trace` is a
    /// function: it captures nothing it could exchange the lent engine with, and returns only
    /// a trace, so the engine owed the publication is the one checked.
    ///
    /// ```compile_fail,E0308
    /// # use exact_core_engine::CoreEngine;
    /// # use exact_engine_origin::Collecting;
    /// # use exact_style_api::StyleTrace;
    /// fn detach(engine: &mut Collecting, spare: &mut CoreEngine) {
    ///     let swap = |lent: &mut CoreEngine, _: u32, _: &str, _: &[u8]| -> Result<StyleTrace, String> {
    ///         std::mem::swap(lent, spare);
    ///         Err(String::new())
    ///     };
    ///     let _ = engine.style_traced(swap, (0, "", &[]));
    /// }
    /// ```
    pub fn style_traced(
        &mut self,
        trace: fn(&mut CoreEngine, Node, &str, &[u8]) -> Result<StyleTrace, String>,
        (node, property, table): (Node, &str, &[u8]),
    ) -> Result<StyleTrace, String> {
        let traced = trace(&mut self.engine, node, property, table);
        self.publish_owed();
        traced
    }

    /// Where plan node `id` (kind 0) or region `id` (kind 2) is written, as the inner
    /// engine places it, then what it left owed.
    #[cfg(any(test, feature = "development"))]
    pub fn located(&mut self, kind: u8, id: u64) -> Option<exact_core_engine::Place> {
        let place = self.engine.located(kind, id);
        self.publish_owed();
        place
    }

    /// The plan an engine opened on `envelope` runs: the envelope's plan with the root slot
    /// that holds the presented window.
    pub fn running_plan(envelope: &[u8]) -> Result<Plan, String> {
        let opened = CollectionPlan::decode_with_account(
            envelope,
            Admission::Open,
            CollectionPlan::decode_extended,
        )
        .map_err(|e| e.to_string())?;
        let mut plan = Plan::decode(&opened.plan().encode()).map_err(|e| e.to_string())?;
        feed_window(&mut plan, opened.declaration())?;
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn running_plan_opens_the_compiled_account_envelope() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contract/tests/fixtures/account/app.contract");
        let compiled = contract::compile_path_collection_mapped(&fixture).unwrap();
        let plan = Collecting::running_plan(&compiled.envelope).unwrap();
        assert_eq!(plan.app_id, compiled.plan.plan().app_id);
        assert!(plan
            .resources
            .iter()
            .any(|r| plan.str(r.source) == "exactAccount"));
        let inner = compiled.plan.plan();
        let declaration = compiled.plan.declaration();
        assert_eq!(plan.slots.len(), inner.slots.len() + 1);
        let window = plan.slots.last().unwrap();
        assert_eq!(plan.str(window.name), declaration.name);
        let region = declaration.region.0 as usize;
        assert_eq!(window.init, inner.regions[region].subject);
        let (subject, _) = plan.read_code_at(plan.regions[region].subject);
        let mut expected = vec![Opcode::LoadSlot as u8];
        expected.extend((inner.slots.len() as u32).to_le_bytes());
        expected.push(Opcode::Return as u8);
        assert_eq!(subject, expected);
    }
}
