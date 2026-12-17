//! Origin collection hooks, account mode, host-driven clock/reply/typing entries, and
//! read-only session inspection on [`CoreEngine`] (non-`no_std` builds only).
#![cfg(not(exact_core_no_std))]

use super::*;
use exact_core_plan::{ActionHook, MAX_CLOCK};
use exact_plan::Value;
use std::cell::RefCell;
use std::rc::Rc;

impl CoreEngine {
    /// Open a dynamic [`CoreEngine`] with account sources (`exactAccount`, `exactSignIn`,
    /// `exactSignOut`) and sealed header handles admitted and enabled.
    #[cfg(not(exact_core_product))]
    pub fn new_with_accounts(
        plan: impl IntoPlan,
        id: u64,
        host: HostInputs,
    ) -> Result<Self, String> {
        Self::new_origin(plan, id, host, true)
    }

    /// Open a dynamic [`CoreEngine`] for an origin-collection or development host,
    /// admitting image nodes (including synthesized tab chrome) and optional account sources.
    #[cfg(not(exact_core_product))]
    pub fn new_origin(
        plan: impl IntoPlan,
        id: u64,
        host: HostInputs,
        accounts: bool,
    ) -> Result<Self, String> {
        let plan = plan.into_plan();
        let links = exact_core_link::development(&plan, host.column, accounts);
        Self::selected(plan, id, host, links)
    }

    /// Whether `plan` declares any app source rows needing a call carrier.
    pub fn has_app_sources(plan: &Plan) -> bool {
        exact_core_plan::has_app_sources(plan)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// The session identifier this engine was constructed with.
    pub fn session(&self) -> u64 {
        self.view.scene.session()
    }

    /// Whether the engine has an open session.
    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }

    /// The decoded plan this engine runs.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Names of app sources declared on this plan that need a host call carrier.
    pub fn own_app_sources(&self) -> Vec<String> {
        exact_core_plan::app_sources(&self.plan)
    }

    /// Current committed elapsed session clock in milliseconds.
    pub fn now_ms(&self) -> f64 {
        self.session.as_ref().map_or(0., Session::now)
    }

    /// Set the initial elapsed session clock reading applied when `open()` boots.
    pub fn set_boot_clock(&mut self, start_ms: f64) {
        self.timing.boot_clock = start_ms;
    }

    /// Lend a live elapsed-time sampler without enabling captured-clock arrival settlement
    /// (origin hosts manage timer cutoffs explicitly via `clock_to` or `Event::Clock`).
    pub fn lend_uncaptured_clock(&mut self, clock: Box<dyn FnMut() -> f64>) -> Verdict {
        self.timing.arm.uncaptured_live = true;
        self.lend_clock(clock)
    }

    /// Current wall-clock host facts (`epoch_at_zero`, `utc_offset`), if configured.
    pub fn wall_time(&self) -> (f64, f64) {
        self.host
            .facts
            .as_deref()
            .or_else(|| self.session.as_ref().and_then(Session::host_facts))
            .map_or((0., 0.), |f| (f.epoch_at_zero, f.utc_offset))
    }

    /// Install or clear a marked-action hook on the open session (used by `exact-engine-origin`).
    pub fn set_action_hook(&mut self, hook: Option<Rc<RefCell<dyn ActionHook>>>) {
        if let Some(session) = self.session.as_mut() {
            session.set_action_hook(hook);
        }
    }

    /// Only actions that read geometry need the current root-relative frames.
    pub(super) fn sync_geometry_frames(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        if !session.needs_geometry(self.admitted.used()) {
            return;
        }
        // A hostless session can run actions without ever taking a revision.
        // Read the same settled boxes as a layout assertion in that case.
        #[cfg(all(feature = "development", not(exact_core_product)))]
        let walked;
        let tables = match &self.view.last {
            Some(view) => &view.tables,
            #[cfg(all(feature = "development", not(exact_core_product)))]
            None if self.inspect.dev.is_some() => {
                let Ok(Some(current)) = self.walk() else {
                    return;
                };
                walked = current;
                &walked
            }
            None => return,
        };
        let session = self.session.as_mut().expect("open session");
        Self::read_action_frames(session, &self.view.numbers, tables);
    }

    pub(crate) fn read_action_frames(
        session: &mut Session<DATA, SELECT>,
        numbers: &exact_core::scene_names::NodeNumbers,
        tables: &exact_scene::Tables,
    ) {
        use exact_core::scene_delta::StringProperty;
        use std::collections::BTreeMap;
        let reader = session.reader();
        let mut origins = BTreeMap::new();
        let mut layout = BTreeMap::new();
        let mut transformed = BTreeMap::new();
        let mut placements = BTreeMap::<_, Placement>::new();
        for node in tables.items.iter().map(|item| &item.node) {
            let Some(row) = reader.resolve(node.node).and_then(|id| reader.get(id)) else {
                continue;
            };
            let parent = row.layout.and_then(|l| l.parent);
            let (px, py): (f64, f64) = parent
                .and_then(|p| origins.get(&p).copied())
                .unwrap_or_default();
            let [dx, dy, width, height] = [node.x, node.y, node.width, node.height].map(f64::from);
            let (x, y) = (px + dx, py + dy);
            let mut placement = parent.and_then(|p| placements.get(&p).copied());
            if let Some(map) = &mut placement {
                map.shift(dx, dy);
            }
            #[cfg(exact_native)]
            if let Some((transform, _)) = tables.sides.transforms.get(&u64::from(node.node)) {
                // A row can carry just the transition policy.
                if transform.scale != 1.
                    || transform.angle != 0.
                    || [
                        transform.tx,
                        transform.ty,
                        transform.tx_pct,
                        transform.ty_pct,
                    ] != [0.; 4]
                {
                    placement
                        .get_or_insert_with(|| Placement::at(x, y))
                        .transform(transform, width, height);
                }
            }
            if let Ok(Some(id)) = row.properties.owned(StringProperty::Id) {
                if !id.is_empty() {
                    let rect = [x, y, width, height];
                    match placement.map(|map| map.frame(width, height)) {
                        Some(bounds) if bounds != rect => {
                            transformed.insert(id.clone(), bounds);
                        }
                        _ => {
                            transformed.remove(&id);
                        }
                    }
                    layout.insert(id, rect);
                }
            }
            // Only descendants travel with the document, in the port's own axes.
            let [across, down] = if node.flags & exact_scene::flag::SCROLLS != 0 {
                Self::travel(session, numbers, row.id)
            } else {
                [0.; 2]
            };
            origins.insert(row.id, (x - across, y - down));
            if let Some(mut map) = placement {
                map.shift(-across, -down);
                placements.insert(row.id, map);
            }
        }
        session.set_action_frames(layout, transformed);
    }

    /// How far a scroller's content has travelled across and down.
    pub(crate) fn travel(
        session: &Session<DATA, SELECT>,
        numbers: &exact_core::scene_names::NodeNumbers,
        id: exact_core::SlotId,
    ) -> [f64; 2] {
        if let Some((top, _)) = session.observed_window_position(id) {
            return [0., top];
        }
        let offset = numbers.scroll_offset(id);
        let horizontal = offset != 0.
            && session
                .core()
                .computed_style(id)
                .is_some_and(|style| Self::horizontal_scroll(&style));
        match horizontal {
            true => [offset, 0.],
            false => [0., offset],
        }
    }

    /// Enable account mode on the open session and return its 32-hex-digit header seal.
    pub fn enable_accounts(&mut self) -> Option<String> {
        self.session.as_mut()?.enable_accounts()
    }

    /// Return the active 32-hex-digit header seal when account mode is enabled.
    pub fn account_seal(&self) -> Option<&str> {
        self.session.as_ref()?.account_seal()
    }

    /// Invoke a named action on the open session directly (used by route/test harnesses).
    pub fn act_by_name(&mut self, name: &str, params: &[Value]) -> Result<(), String> {
        let Some(session) = self.session.as_mut() else {
            return Err("session ended".into());
        };
        let Some(id) = self
            .plan
            .actions
            .iter()
            .position(|a| self.plan.str(a.name) == name)
            .map(|i| exact_plan::ActionsId(i as u32))
        else {
            return Err(format!("unknown action {name}"));
        };
        let prev_router = self.plan.router.and_then(|s| session.slot(s).cloned());
        session.action(id, params).map_err(|e| format!("{e:?}"))?;
        let routed = ROUTES
            && self
                .plan
                .router
                .is_some_and(|s| session.slot(s) != prev_router.as_ref());
        if routed {
            routing::reproject::<DATA, ROUTES, SELECT>(
                &self.plan,
                session,
                self.window.split_geometry(),
                &mut self.url,
                &mut self.view.entries,
                &self.view.covered,
            );
        }
        let webpage_origin = self.window.webpage_origin.clone();
        let (did_reset, opened) = Self::collect_window_commit(session, webpage_origin.as_deref());
        self.view.status.changed(routed);
        self.apply_window_commit(routed, did_reset, opened);
        Ok(())
    }

    /// Read a root slot's committed value by its declared Contract name.
    pub fn slot_by_name(&self, name: &str) -> Option<&Value> {
        self.session.as_ref()?.slot_by_name(name)
    }

    /// Read a root derive's committed value by its declared Contract name.
    pub fn derive_by_name(&self, name: &str) -> Option<&Value> {
        self.session.as_ref()?.derive_by_name(name)
    }

    /// Read a scalar resource's settled value by its declared Contract name.
    pub fn resource_by_name(&self, name: &str) -> Option<&Value> {
        self.session.as_ref()?.resource_by_name(name)
    }

    /// Return `(resource_name, failure_message)` for every failed resource.
    pub fn failed_resources(&self) -> Vec<(String, String)> {
        self.session
            .as_ref()
            .map_or_else(Vec::new, Session::failed_resources)
    }

    /// The committed failure of a named send, including a reply that failed to decode.
    pub fn failed_send(&self, name: &str) -> Option<String> {
        let (_, Value::Option(Some(failure))) = self.session.as_ref()?.mutation_snapshot(name)?
        else {
            return None;
        };
        let message = match failure.as_ref() {
            Value::Record(fields) => fields.get(1).and_then(Value::as_str),
            _ => None,
        };
        Some(message.unwrap_or("failed").to_owned())
    }

    /// Append a line to the open session's journal buffer.
    pub fn push_log(&mut self, line: String) {
        if let Some(session) = self.session.as_mut() {
            session.push_log(line);
        }
    }

    /// Apply explicit root-slot writes as a `Cause::Deliver(ticket)` turn (used by
    /// `exact-engine-origin` to publish port answers and owed window projections).
    /// On refusal, `fallback_facts` supplies any port-fact slot writes that must stand
    /// through rollback so immediate reads and the next settled turn observe them.
    pub fn apply_origin_writes(
        &mut self,
        ticket: Ticket,
        writes: Vec<(exact_plan::SlotsId, Value)>,
        journal_lines: Vec<String>,
        fallback_facts: impl FnOnce() -> Vec<(exact_plan::SlotsId, Value)>,
    ) -> Verdict {
        let Some(session) = self.session.as_mut() else {
            return Verdict::Ended;
        };
        let index = self.log.forgotten + self.log.turns.len() as u64;
        let webpage_origin = self.window.webpage_origin.clone();
        match session.write_slots(writes, journal_lines) {
            Ok(changed) => {
                let routed = ROUTES && self.plan.router.is_some_and(|s| changed.contains(&s));
                if routed {
                    routing::reproject::<DATA, ROUTES, SELECT>(
                        &self.plan,
                        session,
                        self.window.split_geometry(),
                        &mut self.url,
                        &mut self.view.entries,
                        &self.view.covered,
                    );
                }
                let (did_reset, opened) =
                    Self::collect_window_commit(session, webpage_origin.as_deref());
                self.view.status.changed(routed);
                let recorded: Vec<Write> = changed
                    .into_iter()
                    .map(|id| {
                        journal::write(
                            &self.plan,
                            id,
                            session.slot(id).expect("committed origin slot"),
                        )
                    })
                    .collect();
                self.record(Cause::Deliver(ticket), Verdict::Accepted, recorded);
                self.apply_window_commit(routed, did_reset, opened);
                Verdict::Accepted
            }
            Err(error) => {
                let facts = fallback_facts();
                if !facts.is_empty() {
                    session.set_slots_direct(&facts);
                }
                let (reason, verdict) = refusal::Reason::delivery(None, error);
                self.log.refused.push((index, reason));
                self.record(Cause::Deliver(ticket), verdict, Vec::new());
                verdict
            }
        }
    }

    /// Settle every timer/poll due by `cutoff_ms` independently of the live clock's current
    /// reading, continuing past refused firings while preserving the first refusal.
    pub fn clock_to(&mut self, cutoff_ms: f64) -> Verdict {
        if self.session.is_none() {
            return Verdict::Ended;
        }
        if !cutoff_ms.is_finite() || cutoff_ms < 0. || cutoff_ms > MAX_CLOCK {
            self.record(
                Cause::Event(Event::Clock {
                    by_ms: Some(cutoff_ms),
                }),
                Verdict::AppRefused,
                Vec::new(),
            );
            return Verdict::AppRefused;
        }
        let mut first_refusal: Option<Verdict> = None;
        for _ in 0..4096 {
            let Some((at, _)) = self.session.as_ref().and_then(Session::due) else {
                break;
            };
            if at > cutoff_ms {
                break;
            }
            let (verdict, halted) = self.drive_due_with_live(cutoff_ms, None, Some(cutoff_ms));
            if verdict != Verdict::Accepted {
                first_refusal.get_or_insert(verdict);
            }
            if !halted {
                break;
            }
            let next_at = self.session.as_ref().and_then(Session::due).map(|(t, _)| t);
            if next_at == Some(at) && verdict != Verdict::Accepted {
                break;
            }
        }
        if let Some(session) = self.session.as_mut() {
            let rem = (cutoff_ms - session.now()).max(0.);
            if rem > 0. {
                let _ = session.advance(rem);
            }
        }
        first_refusal.unwrap_or(Verdict::Accepted)
    }

    /// Whether a reply under `capability` is currently live and admitted.
    pub fn admits_reply(&self, capability: &Capability) -> Result<(), Verdict> {
        self.check_reply_admitted(capability)
    }

    /// Deliver a reply after checking admission, notifying `admitted` before landing it.
    pub fn deliver_recorded(
        &mut self,
        capability: &Capability,
        reply: Reply,
        admitted: impl FnOnce(&Reply),
    ) -> Result<Verdict, Verdict> {
        self.admits_reply(capability)?;
        admitted(&reply);
        Ok(self.deliver(capability, reply))
    }

    /// Dispatch a development carrier's text input to the active field matching `test_id`,
    /// draining queued inputs first and returning whether the field is secure (`Some(secure)`),
    /// or `Ok(None)` when no eligible text field has `test_id`.
    pub fn type_from_host(&mut self, test_id: &str, text: String) -> Result<Option<bool>, Verdict> {
        self.drain();
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        let eligible = |slot: exact_core::SlotId| {
            let (kind, site) = self.view.sites.site(session.core(), slot)?;
            #[cfg(any(not(exact_core_product), exact_date_input))]
            let accepts = matches!(
                kind,
                exact_scene::Kind::Field | exact_scene::Kind::Date | exact_scene::Kind::Time
            );
            #[cfg(not(any(not(exact_core_product), exact_date_input)))]
            let accepts = kind == exact_scene::Kind::Field;
            if !accepts {
                return None;
            }
            let node = session.reader().number(slot)?;
            (!self.covers(slot, node)).then_some((slot, site, node))
        };
        let mut chosen = session.target(test_id).and_then(eligible);
        if chosen.is_none() {
            session.for_each_test_identifier(|slot, name| {
                if chosen.is_none() && name == test_id {
                    chosen = eligible(slot);
                }
            });
        }
        let Some((slot, site, node)) = chosen else {
            return Ok(None);
        };
        let secure = self.is_secure_slot(session, slot, site);
        let queued = self.post(Event::Text { node, text });
        let verdict = if queued == Verdict::Queued {
            self.run()
        } else {
            queued
        };
        if verdict == Verdict::Accepted {
            Ok(Some(secure))
        } else {
            Err(verdict)
        }
    }

    /// Return all currently mounted scrollable (`List` or `ScrollView`) host node IDs in preorder.
    pub fn scrollable(&self) -> Vec<u32> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let core = session.core();
        let reader = session.reader();
        let mut stack: Vec<_> = self.view.sites.roots.iter().copied().rev().collect();
        let mut out = Vec::new();
        while let Some(slot) = stack.pop() {
            let is_scroll = self
                .view
                .sites
                .site(core, slot)
                .filter(|(_, s)| s.declaration != exact_core_plan::lists::VIEW)
                .is_some_and(|(_, s)| {
                    let kind = self.plan.node(exact_plan::NodesId(s.declaration)).node_type;
                    kind == exact_core_plan::vocab::NodeType::List as u8
                        || kind == exact_core_plan::vocab::NodeType::ScrollView as u8
                });
            if is_scroll {
                if let Some(host_id) = reader.number(slot) {
                    out.push(host_id);
                }
            }
            let order = reader.child_order(slot);
            for i in (0..order.len()).rev() {
                if let Some(child) = order.get(i) {
                    stack.push(child);
                }
            }
        }
        out
    }

    /// Return all currently mounted image (`NodeType::Image`) host node IDs in preorder.
    pub fn image_nodes(&self) -> Vec<u32> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let core = session.core();
        let reader = session.reader();
        let mut stack: Vec<_> = self.view.sites.roots.iter().copied().rev().collect();
        let mut out = Vec::new();
        while let Some(slot) = stack.pop() {
            let is_image = self
                .view
                .sites
                .site(core, slot)
                .filter(|(_, s)| s.declaration != exact_core_plan::lists::VIEW)
                .is_some_and(|(_, s)| {
                    self.plan.node(exact_plan::NodesId(s.declaration)).node_type
                        == exact_core_plan::vocab::NodeType::Image as u8
                });
            if is_image {
                if let Some(host_id) = reader.number(slot) {
                    out.push(host_id);
                }
            }
            let order = reader.child_order(slot);
            for i in (0..order.len()).rev() {
                if let Some(child) = order.get(i) {
                    stack.push(child);
                }
            }
        }
        out
    }

    /// Replay a journaled event (preserving admitted observation generation mapping when active).
    #[doc(hidden)]
    pub fn replay_journal_event(
        &mut self,
        event: Event,
        arrival: Option<Arrival>,
        admitted_observation: bool,
    ) -> Verdict {
        #[cfg(exact_native)]
        let (event, original_generation) = {
            let mut event = event;
            let generation = match &mut event {
                Event::Observed { record, .. } if admitted_observation => Some(core::mem::replace(
                    &mut record.generation,
                    self.view.scene.snapshot().header.generation,
                )),
                _ => None,
            };
            (event, generation)
        };
        #[cfg(not(exact_native))]
        let _ = admitted_observation;
        let from = self.next_turn_index();
        let verdict = self.replay_event(event, arrival);
        #[cfg(exact_native)]
        if let Some(generation) = original_generation {
            for turn in self.turns_from_mut(from) {
                if let Cause::Event(Event::Observed { record, .. }) = &mut turn.cause {
                    record.generation = generation;
                }
            }
        }
        #[cfg(not(exact_native))]
        let _ = from;
        verdict
    }

    /// The scene document generation currently bound to this engine's publisher.
    #[doc(hidden)]
    pub fn scene_generation(&self) -> u32 {
        self.view.generation
    }

    /// Preserve a session's scene document generation across journal replay before any
    /// revision is published on the fresh engine.
    #[doc(hidden)]
    pub fn restore_scene_generation(&mut self, generation: u32) {
        if generation == 0 {
            return;
        }
        self.view.generation = generation;
        #[cfg(not(exact_native))]
        self.view.scene.set_generation(generation);
        #[cfg(exact_native)]
        if let Ok(scene) = Scene::new(self.view.scene.session(), generation) {
            self.view.scene = scene;
        }
    }

    /// Finalize journal replay, discarding any uncommitted dialog presentation state.
    #[doc(hidden)]
    pub fn finish_journal_replay(&mut self) -> bool {
        #[cfg(exact_native)]
        {
            if self.view.dialogs.discard_replay() {
                if let Ok(fresh) = self
                    .receiver
                    .epoch
                    .construction(self.view.scene.session())
                    .stamp
                    .scene_generation()
                {
                    self.view.generation = fresh;
                    if let Ok(scene) = Scene::new(self.view.scene.session(), fresh) {
                        self.view.scene = scene;
                    }
                }
                return true;
            }
            return false;
        }
        #[cfg(not(exact_native))]
        false
    }

    /// Install the delivered plan's development site table; release products omit this call.
    pub fn development_sites(&mut self, bytes: &[u8]) -> Result<(), String> {
        let encoded = self.plan().encode();
        let table = sites::DevelopmentSites::read(bytes, &encoded)?;
        self.inspect.sites = Some(table);
        #[cfg(all(feature = "development", not(exact_core_product)))]
        self.install_dev_table(bytes, &encoded)?;
        Ok(())
    }

    /// Visit each live node's `(slot, host_id, test_id)` when the session or epoch moved past
    /// `since`, returning the new `(session_id, epoch)`.
    pub fn test_identifiers(
        &self,
        since: Option<(u64, u64)>,
        mut f: impl FnMut(u32, u32, &str),
    ) -> Option<(u64, u64)> {
        let session = self.session.as_ref()?;
        let reader = session.reader();
        let state = (self.view.scene.session(), reader.epoch());
        if since == Some(state) {
            return None;
        }
        session.for_each_test_identifier(|id, name| {
            if let Some(number) = reader.number(id) {
                f(id.slot, number, name);
            }
        });
        Some(state)
    }

    /// Whether a text edit for this displayed field target is waiting in the input queue.
    pub fn field_edit_queued(&self, target: Target) -> bool {
        let live_matches = || {
            self.session.as_ref().is_none_or(|session| {
                self.view
                    .numbers
                    .resolve(&session.reader(), target.node)
                    .is_none_or(|id| id.generation == target.generation)
            })
        };
        self.queue.iter().any(|item| match &item.event {
            Event::Shown {
                generation, input, ..
            } => matches!(
                input.as_ref(),
                Event::Text { node, .. } if *node == target.node && *generation == target.generation
            ),
            Event::Text { node, .. } => *node == target.node && live_matches(),
            Event::Observed { record, .. } => {
                record.node == target.node
                    && record.node_generation == target.generation
                    && matches!(
                        exact_scene::Observed::of(record.kind),
                        Some(exact_scene::Observed::Value | exact_scene::Observed::Composition)
                    )
            }
            _ => false,
        })
    }

    /// Post a field value or composition observation with capture-time privacy policy.
    #[cfg(exact_native)]
    pub fn post_observation(&mut self, input: ShownInput) -> Verdict {
        let (event, secure) = input.into_parts();
        let is_field = matches!(
            &event,
            Event::Observed { record, .. }
                if matches!(
                    exact_scene::Observed::of(record.kind),
                    Some(exact_scene::Observed::Composition | exact_scene::Observed::Value)
                )
        );
        if !is_field {
            return Verdict::AppRefused;
        }
        self.push_input(event, secure, false, None, clock_arm::PostedOrder::Arrival)
    }

    /// Kept turn records starting at `from` or the oldest record still kept.
    pub fn call_turn_heads(&self, from: u64) -> impl Iterator<Item = &Turn> + '_ {
        self.call_turns(from)
    }

    /// Kept turn records starting at `from` or the oldest record still kept.
    pub fn call_turns(&self, from: u64) -> impl Iterator<Item = &Turn> + '_ {
        let offset = usize::try_from(from.saturating_sub(self.log.forgotten)).unwrap_or(usize::MAX);
        self.log.turns.get(offset..).unwrap_or_default().iter()
    }

    /// The newest kept turn record, if any.
    pub fn latest_turn(&self) -> Option<&Turn> {
        self.log.turns.last()
    }

    /// Why an app-call reply to `ticket` was refused when its payload failed type checks.
    pub fn call_refusal(&self, ticket: Ticket) -> Option<&str> {
        self.calls.refusals.get(&ticket).map(String::as_str)
    }

    /// Take the app-call ticket lookup counter (and arm the history-scan seed if requested).
    pub fn take_ticket_visits(&self, seed_scan: bool) -> usize {
        self.calls.keep_finished.set(seed_scan);
        self.calls.ticket_visits.take()
    }

    /// Record the host window's dark appearance preference for Canvas 2D draws.
    pub fn set_platform_dark(&mut self, dark: bool) -> bool {
        let changed = self.host.platform_dark != dark;
        self.host.platform_dark = dark;
        changed
    }

    /// Current host window dark appearance preference.
    pub fn platform_dark(&self) -> bool {
        self.host.platform_dark
    }

    /// Record an external delivery verdict (such as a Canvas 2D draw reply) in the turn log.
    pub fn record_external_delivery(&mut self, ticket: Ticket, verdict: Verdict) -> Verdict {
        self.record(Cause::Deliver(ticket), verdict, Vec::new());
        verdict
    }

    /// Drain all currently queued events (used by wrapper engines that drain before sync).
    /// Drops any dispatch-fenced input fail-closed (`P13`) because raw `Vec<Event>` cannot carry
    /// fence metadata across the transfer.
    pub fn take_posted_events(&mut self) -> Vec<Event> {
        #[cfg(exact_back_fence_active)]
        if !self.back_fences.1.is_empty() {
            let base = self.back_fences.0;
            let fenced = core::mem::take(&mut self.back_fences.1);
            return self
                .queue
                .drain(..)
                .enumerate()
                .filter(|&(i, _)| {
                    !fenced
                        .iter()
                        .any(|&(k, _)| k == base.wrapping_add(i as u64))
                })
                .map(|(_, item)| item.event)
                .collect();
        }
        self.queue.drain(..).map(|item| item.event).collect()
    }

    /// Restore drained events back onto the input queue.
    pub fn restore_posted_events(&mut self, events: Vec<Event>) {
        for event in events {
            let _ = self.enqueue(event, false, false);
        }
    }
}

/// Keep the local axes until the reader asks for a bounding box. Taking
/// bounds at each ancestor would inflate a child under opposite rotations.
#[derive(Clone, Copy)]
struct Placement {
    origin: [f64; 2],
    axes: [f64; 4],
}

impl Placement {
    #[cfg(exact_native)]
    fn at(x: f64, y: f64) -> Self {
        Self {
            origin: [x, y],
            axes: [1., 0., 0., 1.],
        }
    }

    fn vector(&self, x: f64, y: f64) -> [f64; 2] {
        let [a, b, c, d] = self.axes;
        [a * x + c * y, b * x + d * y]
    }

    fn shift(&mut self, x: f64, y: f64) {
        let [dx, dy] = self.vector(x, y);
        self.origin[0] += dx;
        self.origin[1] += dy;
    }

    #[cfg(exact_native)]
    fn transform(&mut self, row: &exact_scene::Transform, width: f64, height: f64) {
        let tx = f64::from(row.tx) + f64::from(row.tx_pct) * 0.01 * width;
        let ty = f64::from(row.ty) + f64::from(row.ty_pct) * 0.01 * height;
        let [dx, dy] = self.vector(tx, ty);
        self.origin[0] += dx;
        self.origin[1] += dy;
        if row.angle == 0. && row.scale == 1. {
            return;
        }
        // The published translation already includes any noncentral scale pivot.
        let half = self.vector(width / 2., height / 2.);
        let scale = f64::from(row.scale);
        if row.angle != 0. {
            // Project the axis rotation onto the layer plane.
            let axis = [row.axis_x, row.axis_y, row.axis_z].map(f64::from);
            let length = axis.iter().map(|n| n * n).sum::<f64>().sqrt();
            let [x, y, z] = axis.map(|n| n / length);
            let (sin, cos) = (f64::from(row.angle) % 360.).to_radians().sin_cos();
            let k = 1. - cos;
            let [a, b] = self.vector(cos + k * x * x, k * x * y + sin * z);
            let [c, d] = self.vector(k * x * y - sin * z, cos + k * y * y);
            self.axes = [a, b, c, d];
        }
        self.axes = self.axes.map(|n| scale * n);
        let next = self.vector(width / 2., height / 2.);
        self.origin[0] += half[0] - next[0];
        self.origin[1] += half[1] - next[1];
    }

    fn frame(&self, width: f64, height: f64) -> [f64; 4] {
        let [a, b, c, d] = self.axes;
        let (ax, ay) = (a * width, b * width);
        let (bx, by) = (c * height, d * height);
        [
            self.origin[0] + ax.min(0.) + bx.min(0.),
            self.origin[1] + ay.min(0.) + by.min(0.),
            ax.abs() + bx.abs(),
            ay.abs() + by.abs(),
        ]
    }
}

#[cfg(test)]
#[path = "origin_hooks_tests.rs"]
mod tests;
