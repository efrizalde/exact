//! Terminal-only atomic `Plan` live reload for `CoreEngine` (LLP 1211.003 D3).
//!
//! Linked only when a terminal host calls these methods; adds zero fields to `CoreEngine`
//! and zero bytes to non-terminal mobile and web builds (P9).

use super::*;
use exact_core_plan::{CarryReport, TerminalCarry};
use exact_plan::Value;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Open a newly constructed terminal `CoreEngine` with an initial [`TerminalSurfaceSample`]
    /// seeded before derives and resource questions run (eliminating spurious default-args boot
    /// calls in `Mode::Inline`), returning the captured root slot initializers.
    pub fn open_terminal_with_surface(
        &mut self,
        url: &str,
        surface: TerminalSurfaceSample,
    ) -> Result<Vec<Option<Value>>, String> {
        let carry = TerminalCarry {
            old_plan: self.plan.clone(),
            root_slots: Vec::new(),
            open_modals: Vec::new(),
            settled_resources: Vec::new(),
            surface,
        };
        let (boot_inits, _) = self.open_with_terminal_carry(url, &carry)?;
        Ok(boot_inits)
    }

    /// Force-refresh all mounted resources backed by `sources` (or all non-runner-owned
    /// resources when `sources` is empty) without requiring a dummy `terminal.seq` argument.
    pub fn refresh_terminal_sources(&mut self, sources: &[&str]) -> Result<bool, String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(false);
        };
        let changed = session
            .refresh_terminal_sources(sources)
            .map_err(|e| format!("terminal source refresh failed: {e:?}"))?;
        if changed {
            self.view.status.changed(false);
        }
        Ok(changed)
    }

    /// Stage a fresh terminal `CoreEngine` for `new_plan` with session id `next_id`,
    /// carrying runtime-mutated root slots (checking `types_compatible` and `boot_inits`),
    /// route URL (falling back to `"/"` if removed), open modals, synchronous surface sample,
    /// and settled resource values. Leaves `self` untouched on any refusal (P13).
    pub fn reload_terminal_plan(
        &self,
        new_plan: Plan,
        next_id: u64,
        boot_inits: &[Option<Value>],
        surface: TerminalSurfaceSample,
    ) -> Result<(Self, Vec<Option<Value>>, CarryReport), String> {
        let carry = self
            .session
            .as_ref()
            .map(|s| s.extract_terminal_carry(boot_inits, surface.clone()))
            .unwrap_or_else(|| TerminalCarry {
                old_plan: self.plan.clone(),
                root_slots: Vec::new(),
                open_modals: Vec::new(),
                settled_resources: Vec::new(),
                surface,
            });
        let mut staged = self.construct_terminal_sibling(new_plan, next_id)?;
        let current_url = if self.url.is_empty() { "/" } else { &self.url };
        let (new_inits, mut report) = match staged.open_with_terminal_carry(current_url, &carry) {
            Ok(ok) => ok,
            Err(_) if current_url != "/" => {
                let mut fallback =
                    self.construct_terminal_sibling((*staged.plan).clone(), next_id)?;
                let (inits, mut rep) = fallback.open_with_terminal_carry("/", &carry)?;
                rep.route_reset = true;
                staged = fallback;
                (inits, rep)
            }
            Err(err) => return Err(err),
        };
        if staged.url != current_url && current_url != "/" {
            report.route_reset = true;
        }
        Ok((staged, new_inits, report))
    }

    /// Drain all currently live ticket IDs so a terminal host can retire them cleanly via
    /// `CallHandler::on_cancelled` when swapping engines (P14).
    pub fn drain_terminal_live_tickets(&self) -> Vec<Ticket> {
        self.session
            .as_ref()
            .map(|s| s.drain_live_tickets())
            .unwrap_or_default()
    }

    fn construct_terminal_sibling(&self, plan: Plan, id: u64) -> Result<Self, String> {
        Self::build_shell(
            Admitted::new(plan, self.links)?,
            id,
            |_| self.window.sibling(),
            self.host.sibling(),
        )
    }

    fn open_with_terminal_carry(
        &mut self,
        url: &str,
        carry: &TerminalCarry,
    ) -> Result<(Vec<Option<Value>>, CarryReport), String> {
        let routed = ROUTES && self.plan.router.is_some();
        let canonical = match (routed, url) {
            (true, _) => exact_core_route::canonical_url(&self.plan, Some(url))
                .map_err(|r| format!("{r:?}"))?,
            (false, "/") => url.into(),
            _ => return Err(format!("open / for a plan without routes (got {url})")),
        };
        let inputs = self
            .host
            .session_inputs(self.view.scene.session(), &self.window);
        let (mut session, boot_inits, report) = self.admitted.boot_terminal_with_carry(
            inputs,
            self.window.viewport,
            &canonical,
            0.,
            carry,
        )?;
        let Some((canonical, entries)) = routing::projection::<DATA, ROUTES, SELECT>(
            &self.plan,
            &session,
            self.window.split_geometry(),
        ) else {
            self.closed = after(self.closed.take(), session.take_layout_retirement());
            return Err(format!(
                "{canonical} launches at a location the table refuses"
            ));
        };
        let writes = journal::initial_writes(&self.plan, &session);
        self.view.entries = entries;
        #[cfg(any(exact_wakelock, feature = "development"))]
        self.wake.open();
        #[cfg(any(exact_orientationlock, feature = "development"))]
        self.orientation.open();
        self.session = Some(session);
        #[cfg(all(not(exact_core_no_std), feature = "typed-drag"))]
        {
            self.drag_owner = Some(drag::Owner::default());
        }
        self.url = canonical.clone();
        self.view.status.changed(false);
        self.record(Cause::Open(canonical), Verdict::Accepted, writes);
        Ok((boot_inits, report))
    }
}
