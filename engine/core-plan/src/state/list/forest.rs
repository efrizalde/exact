//! A traversal prepares each window where its port occurs. Placement and the
//! registry change belong to the same turn as the enclosing forest.
use super::*;
use alloc::collections::VecDeque;
use exact_core::Directory;
use exact_core::Ordered;
use exact_core_regions::template::{Forest, Sole};

pub(in crate::state) struct Payload {
    pub(in crate::state) program: Box<dyn Any>,
    pub(in crate::state) windows: Windows,
}

pub(in crate::state) struct Sites<'a> {
    windows: &'a Windows,
    program: rows::Program<'a>,
    changed: &'a BTreeSet<usize>,
    writes: &'a LocalWrites<Value>,
    kept: Option<&'a dyn Any>,
    landing: Landing,
    wanted: BTreeSet<SlotId>,
    earlier: Option<VecDeque<(Vec<u32>, SlotId)>>,
    preserved: Option<BTreeMap<String, Pending>>,
}

#[derive(Default)]
pub(in crate::state) struct Landing {
    found: BTreeMap<String, Pending>,
    placed: BTreeMap<SlotId, String>,
    retained: BTreeSet<SlotId>,
    replaced: Vec<SlotId>,
    scheduled: BTreeMap<SlotId, Pending>,
    budget: Budget,
    released: BTreeSet<SlotId>,
    retiring: BTreeSet<SlotId>,
    whole: bool,
    panels: Option<crate::tabs::Facts>,
}

enum Pending {
    New(Window, Vec<Node<Value>>),
    Edit(PreparedList, Realized),
    Kept(usize, Option<SoleSite>),
}

impl Pending {
    fn bytes(&self) -> usize {
        match self {
            Self::New(window, _) => window.list.bytes,
            Self::Edit(_, realized) => realized.bytes,
            Self::Kept(bytes, _) => *bytes,
        }
    }

    fn panel_facts<'a>(
        &'a self,
        old: Option<&'a Window>,
    ) -> Option<(&'a str, Vec<&'a crate::tabs::Facts>)> {
        match self {
            Self::Edit(_, realized) => {
                let old = &old.expect("edited window").list;
                Some((old.node_path(), realized.panel_facts(old)))
            }
            Self::New(window, _) => Some((window.list.node_path(), window.list.panel_facts())),
            Self::Kept(..) => None,
        }
    }
}

// Converting even an empty option through a closure can keep the renderer's
// vtable alive. Select both trait conversions before creating the vtables.
pub(in crate::state) fn row_hook<'a, const SELECT: u32>(
    sites: Option<&'a RefCell<Sites<'_>>>,
) -> Option<&'a dyn rows::WindowHook> {
    if const { SELECT & crate::WINDOWS != 0 } {
        sites.map(|s| s as &dyn rows::WindowHook)
    } else {
        None
    }
}

pub(in crate::state) fn sole<'a, const SELECT: u32>(
    sites: Option<&'a mut Sites<'_>>,
) -> exact_core_regions::template::Hook<'a> {
    if const { SELECT & crate::WINDOWS != 0 } {
        sites.map(|s| s as &mut dyn Sole)
    } else {
        None
    }
}

impl Sole for Sites<'_> {
    fn keeps(&self, _: &Plan, region: u32, _: bool) -> bool {
        self.keeps_window(region)
    }

    fn tracks_owned(&self) -> bool {
        false
    }

    fn entered_fill(&self) {}

    fn selects_panels(&self) -> bool {
        self.preserved.is_none()
    }

    fn keeps_window(&self, region: u32) -> bool {
        self.windows.regions.contains(&region)
    }

    fn begin(&mut self) {
        self.landing = Landing {
            whole: true,
            ..Landing::default()
        };
    }

    /// The refusal is bare: the binding or region that charged it names its site.
    fn charge_outer(&mut self, _: &Plan, bytes: usize) -> Result<(), Trap> {
        let budget = &mut self.landing.budget;
        budget.outer = budget.outer.saturating_add(bytes);
        if budget.outer > budget.remaining_for_outer() {
            return Err(Trap::ValueTooLarge { pc: 0 });
        }
        Ok(())
    }

    fn release_outer(&mut self, bytes: usize) {
        self.landing.budget.outer -= bytes;
    }

    fn outer_bytes(&self) -> usize {
        self.landing.budget.outer
    }

    fn retain(&mut self, path: &str, outer: usize) -> bool {
        // A scroll can replace the mounted rows and their charge between
        // whole renders. Consult the current registry, including ports in
        // keyed arms. If any charge would fail, replay in declaration order.
        let ports = || {
            self.windows
                .registry
                .paths
                .range_from(path)
                .take_while(|(key, _)| key.starts_with(path))
                .filter(|(key, _)| {
                    matches!(key.as_bytes().get(path.len()), None | Some(b'/' | b':'))
                })
        };
        let mut budget = self.landing.budget;
        budget.outer += outer;
        if budget.outer > budget.remaining_for_outer() {
            return false;
        }
        for (_, &id) in ports() {
            let list = &self.windows.get(id).expect("mounted window").list;
            if self.wanted.contains(&id) || budget.charge(list.bytes, list.site.region).is_err() {
                return false;
            }
        }
        self.landing.budget = budget;
        self.landing.retained.extend(ports().map(|(_, &id)| id));
        true
    }

    fn collects_panel_facts(&self) -> bool {
        self.windows.select.is_some()
    }

    fn panel_facts(&mut self, facts: Box<dyn Any>) {
        self.landing.panels = Some(*facts.downcast().expect("enclosing panel facts"));
    }

    fn window_facts(&self, node: &str) -> Option<Vec<&dyn Any>> {
        let old = (self.windows.registry.find(node)).and_then(|id| self.windows.get(id));
        let found = self.landing.found.get(node);
        let facts = match found.and_then(|pending| pending.panel_facts(old)) {
            Some((_, facts)) => facts,
            None => old?.list.panel_facts(),
        };
        Some(facts.into_iter().map(|facts| facts as &dyn Any).collect())
    }

    fn placed(&mut self, key: &str, id: SlotId) -> bool {
        if let Some((key, _)) = self.landing.found.get_key_value(key) {
            self.landing.placed.insert(id, key.clone());
            true
        } else {
            false
        }
    }

    fn replaced(&mut self, ids: &[SlotId]) {
        self.landing
            .replaced
            .extend(ids.iter().filter(|id| self.windows.get(**id).is_some()));
    }

    fn retiring(&mut self, ids: &[SlotId]) {
        for &id in ids {
            let Some(window) = self.windows.get(id) else {
                continue;
            };
            if self.landing.found.contains_key(window.list.node_path()) {
                continue;
            }
            self.landing.retiring.insert(id);
            self.released(&[id]);
        }
    }

    fn released(&mut self, ids: &[SlotId]) {
        for &id in ids {
            let Some(window) = self.windows.get(id) else {
                continue;
            };
            if let Some(pending) = self.landing.scheduled.remove(&id) {
                self.landing.budget.uncharge(pending.bytes());
            }
            self.release(id, window.list.bytes);
        }
    }

    fn schedules(&self) -> bool {
        !self.wanted.is_empty()
    }

    fn before_kept(
        &mut self,
        p: &Plan,
        node: SlotId,
        scope: &mut dyn Scope,
        turn: &Turn<'_>,
    ) -> Result<(), Trap> {
        let node = turn
            .document_order(node)
            .map_err(|_| Trap::Malformed { pc: 0 })?;
        let work = turn.table_work();
        let build = self.earlier.is_none();
        #[cfg(test)]
        let build = build || self.windows.rescan_schedule;
        if build {
            self.earlier = Some(
                self.order_affected(turn)
                    .map_err(|_| Trap::Malformed { pc: 0 })?,
            );
        }
        let mut earlier = self.earlier.take().expect("ordered window ports");
        while earlier.front().is_some_and(|(at, _)| *at < node) {
            let (_, id) = earlier.pop_front().expect("earlier window");
            work.count(|count| count.port_schedule_entries += 1);
            let path = &self
                .windows
                .get(id)
                .expect("affected window")
                .list
                .site
                .node;
            if self.landing.retiring.contains(&id)
                || self.landing.found.contains_key(path)
                || self.landing.placed.contains_key(&id)
                || self.landing.scheduled.contains_key(&id)
                || turn.collection(id).is_none()
            {
                continue;
            }
            let pending = self.prepare_kept(
                id,
                None,
                p,
                scope,
                self.writes,
                self.landing.budget.remaining(),
            )?;
            let region = self
                .windows
                .get(id)
                .expect("affected window")
                .list
                .site
                .region;
            self.landing.budget.charge(pending.bytes(), region)?;
            self.landing.scheduled.insert(id, pending);
        }
        self.earlier = Some(earlier);
        Ok(())
    }

    fn render(
        &mut self,
        _: &Forest,
        site: SoleSite,
        p: &Plan,
        scope: &mut dyn Scope,
        writes: &LocalWrites<Value>,
        _: &mut Instances<Value>,
    ) -> Result<(Vec<Node<Value>>, usize), Trap> {
        let path = site.node.clone();
        // Another panel pass can revisit a pending port. Drop its index journal first.
        if let Some(previous) = self.landing.found.remove(&path) {
            self.landing.budget.uncharge(previous.bytes());
        }
        if let Some(id) = self.windows.registry.find(&path) {
            if let Some(previous) = self.landing.scheduled.remove(&id) {
                self.landing.budget.uncharge(previous.bytes());
            }
            let old = self.windows.get(id).expect("retained window").list.bytes;
            self.release(id, old);
        }
        let region = site.region;
        let earlier = scope.reads().map(core::mem::take);
        let result = match self
            .preserved
            .as_mut()
            .and_then(|ports| ports.remove(&path))
        {
            Some(pending) => Ok((pending, Vec::new())),
            None => self.prepare(site, p, scope, writes),
        };
        if let (Some(reads), Some(earlier)) = (scope.reads(), earlier) {
            *reads = earlier;
        }
        let (pending, preview) = result?;
        #[cfg(test)]
        self.windows
            .previewed
            .set(self.windows.previewed.get() + preview.len());
        let bytes = pending.bytes();
        self.landing.budget.charge(bytes, region)?;
        self.landing.found.insert(path, pending);
        // The shared budget owns the port's bytes. The walk accounts for outer rows.
        Ok((preview, 0))
    }
}

impl<'a> Sites<'a> {
    pub(super) fn scroll(
        &mut self,
        id: SlotId,
        next: List,
        window: Vec<Child>,
        armed: IndexTurn,
        p: &Plan,
        scope: &mut dyn Scope,
    ) -> Result<(), rows::Failure> {
        let old = self.windows.get(id).expect("scrolled window");
        let budget = &mut self.landing.budget;
        budget.remove(old.list.bytes)?;
        let realized = within(&next.site.frames, scope, |scope| {
            next.realize(
                window,
                &old.list,
                &self.program,
                p,
                scope,
                self.changed,
                &old.live,
                self.writes,
                false,
                budget.remaining(),
            )
        })?;
        budget.charge(realized.bytes, next.site.region)?;
        let prepared = PreparedList {
            next,
            index_turn: Some(armed),
            work: (0, 0),
            enclosing_changed: false,
        };
        self.landing
            .scheduled
            .insert(id, Pending::Edit(prepared, realized));
        Ok(())
    }

    pub(in crate::state) fn into_landing(self) -> Landing {
        self.landing
    }

    pub(in crate::state) fn resume(mut self, landing: Landing) -> Self {
        self.landing = landing;
        self
    }

    fn prepare(
        &self,
        site: SoleSite,
        p: &Plan,
        scope: &mut dyn Scope,
        writes: &LocalWrites<Value>,
    ) -> Result<(Pending, Vec<Node<Value>>), Trap> {
        let panels =
            crate::tabs::collecting_rows(crate::lists::cells::authored(self.program.program));
        let old = self
            .windows
            .registry
            .find(&site.node)
            .and_then(|id| self.windows.get(id));
        let Some(old) = old else {
            let mut live = Instances::default();
            let (nodes, list) = List::new(
                site,
                &self.program,
                p,
                scope,
                &Instances::default(),
                writes,
                &mut live,
                self.landing.budget.remaining(),
            )?;
            let preview = if panels { nodes.clone() } else { Vec::new() };
            return Ok((Pending::New(Window { list, live }, nodes), preview));
        };
        // A row first reached on scroll may read a local that no mounted row
        // has read. Keep the new site even when the mounted rows can stand.
        let enclosing_write = self.writes.keys().any(|key| below(key, &site.node));
        let change = old.list.enclosing_change(p, &site);
        let update_site = enclosing_write || change == EnclosingChange::Context;
        let refresh_keys = enclosing_write
            && old
                .list
                .enclosing_reads(old.list.subject.iter().copied(), self.writes);
        let refresh_rows = update_site && old.live.binds()
            || enclosing_write && old.list.enclosing_reads(old.list.body_cells(), self.writes);
        // A panel the render asks for inside the window is a write below its node. A window
        // at the region's root stands for the rows themselves, whose facts it previews.
        let local = self.writes.keys().any(|key| below(&site.node, key))
            || (panels && writes.keys().any(|key| below(&site.node, key)));
        #[cfg(test)]
        let previews = panels && self.windows.preview_panels;
        #[cfg(not(test))]
        let previews = false;
        if !(previews || (panels && site.node.is_empty()))
            && !(update_site && old.list.options.follow_reader.is_some())
            && !refresh_keys
            && !refresh_rows
            && !local
            && !change.refreshes_rows()
            && !old.list.reads_any(self.changed)
        {
            // The selection reads the rows' retained facts through the hook.
            if panels {
                let rows = old.list.panel_facts();
                let authored = crate::lists::cells::authored(self.program.program);
                crate::tabs::kept_window(authored, &site.node, rows);
            }
            let site = update_site.then_some(site);
            return Ok((Pending::Kept(old.list.bytes, site), Vec::new()));
        }
        let mut inside = self.writes.clone();
        if panels {
            inside.extend(
                writes
                    .iter()
                    .filter(|(key, _)| below(&site.node, key))
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        let mut pending =
            old.list
                .prepare(Some(site), &self.program, p, scope, self.changed, &inside)?;
        pending.enclosing_changed |= refresh_rows;
        let realized = pending.next.realize(
            pending.next.children()?,
            &old.list,
            &self.program,
            p,
            scope,
            self.changed,
            &old.live,
            &inside,
            pending.enclosing_changed,
            self.landing.budget.remaining(),
        )?;
        let mut preview = Vec::new();
        if panels {
            let mut live = Instances::default();
            for (child, _, fresh) in &realized.children {
                let node = match fresh {
                    Some(row) => row.node.clone(),
                    None => {
                        pending
                            .next
                            .render(
                                *child,
                                &self.program,
                                p,
                                scope,
                                &old.live,
                                &inside,
                                &mut live,
                                MAX_STRING,
                            )?
                            .node
                    }
                };
                preview.push(node);
            }
        }
        Ok((Pending::Edit(pending, realized), preview))
    }

    fn order_affected(&self, turn: &Turn<'_>) -> Result<VecDeque<(Vec<u32>, SlotId)>, CoreFault> {
        let mut ports = self
            .wanted
            .iter()
            .filter(|id| !self.landing.retiring.contains(id))
            .map(|&id| {
                turn.table_work()
                    .count(|count| count.port_schedule_entries += 1);
                Ok((turn.document_order(id)?, id))
            })
            .collect::<Result<Vec<_>, CoreFault>>()?;
        ports.sort_unstable();
        Ok(ports.into())
    }

    pub(in crate::state) fn prepare_turn(
        &mut self,
        work: &exact_core::table_work::TableWork,
    ) -> LocalWrites<Value> {
        let outer = self
            .writes
            .iter()
            .filter(|(address, _)| self.windows.write_owner(address).is_none())
            .map(|(address, values)| (address.clone(), values.clone()))
            .collect();
        self.wanted = self.windows.affected(self.changed, self.writes, work);
        for &id in &self.wanted {
            let list = &self.windows.get(id).expect("affected window").list;
            self.landing.budget.uncharge(list.bytes);
            self.landing.released.insert(id);
        }
        outer
    }

    fn release(&mut self, id: SlotId, bytes: usize) {
        if !self.landing.whole && self.landing.released.insert(id) {
            self.landing.budget.uncharge(bytes);
        }
    }

    fn prepare_kept(
        &self,
        id: SlotId,
        site: Option<&SoleSite>,
        p: &Plan,
        scope: &mut dyn Scope,
        writes: &LocalWrites<Value>,
        limit: usize,
    ) -> Result<Pending, Trap> {
        let old = self.windows.get(id).expect("affected window");
        let frames = &site.unwrap_or(&old.list.site).frames;
        let earlier = scope.reads().map(core::mem::take);
        let prepared = within(frames, scope, |scope| {
            let prepared =
                old.list
                    .prepare(site.cloned(), &self.program, p, scope, self.changed, writes)?;
            let realized = prepared.next.realize(
                prepared.next.children()?,
                &old.list,
                &self.program,
                p,
                scope,
                self.changed,
                &old.live,
                writes,
                prepared.enclosing_changed,
                limit,
            )?;
            Ok(Pending::Edit(prepared, realized))
        });
        if let (Some(reads), Some(earlier)) = (scope.reads(), earlier) {
            *reads = earlier;
        }
        prepared
    }

    fn open_window_panels(
        &self,
        p: &Plan,
        turn: &Turn<'_>,
        scope: &mut dyn Scope,
        selection: crate::tabs::WindowSelection<'_>,
        whole: bool,
        budget: &mut Budget,
        pending: &mut BTreeMap<SlotId, Pending>,
        read: &mut Option<BTreeSet<usize>>,
    ) -> Result<LocalWrites<Value>, rows::Failure> {
        let Some(select) = self.windows.select else {
            return Ok(LocalWrites::new());
        };
        let informs = |facts: &&crate::tabs::Facts| facts.informs_selection();
        let changed = pending.iter().any(|(&id, change)| {
            change
                .panel_facts(self.windows.get(id))
                .is_some_and(|(_, facts)| {
                    let held = self
                        .windows
                        .get(id)
                        .map(|w| w.list.panel_facts())
                        .unwrap_or_default();
                    !held
                        .into_iter()
                        .filter(informs)
                        .eq(facts.into_iter().filter(informs))
                })
        });
        if !whole && !changed {
            return Ok(LocalWrites::new());
        }
        let mut asked = BTreeMap::<SlotId, LocalWrites<Value>>::new();
        let mut enclosing = LocalWrites::new();
        loop {
            let facts = pending
                .iter()
                .filter_map(|(&id, change)| change.panel_facts(self.windows.get(id)))
                .collect();
            let (openings, cells) = (select.0)(selection, scope, &facts)?;
            read.get_or_insert_with(BTreeSet::new).extend(cells);
            let paths: BTreeMap<_, _> = pending
                .iter()
                .filter_map(|(&id, change)| match change {
                    Pending::New(window, _) => Some((window.list.node_path(), id)),
                    _ => None,
                })
                .collect();
            let mut affected = BTreeSet::new();
            for site in openings {
                let fresh = site
                    .rmatch_indices("/0:")
                    .find_map(|(at, _)| paths.get(&site[..at]).copied());
                if let Some(id) = fresh.or_else(|| self.windows.write_owner(&site)) {
                    if fresh.is_some() || turn.collection(id).is_some() {
                        let asks = asked.entry(id).or_insert_with(|| self.writes.clone());
                        if asks.insert(site, Default::default()).is_none() {
                            affected.insert((turn.document_order(id)?, id));
                        }
                    }
                } else {
                    enclosing.entry(site).or_default();
                }
            }
            if affected.is_empty() {
                return Ok(enclosing);
            }
            for (_, id) in affected {
                let old = self.windows.get(id);
                let prior = pending.remove(&id);
                let was = prior
                    .as_ref()
                    .map(Pending::bytes)
                    .unwrap_or_else(|| old.expect("retained port").list.bytes);
                budget.remove(was)?;
                let writes = &asked[&id];
                let (region, change) = match prior {
                    Some(Pending::Edit(prepared, prior)) => {
                        let old = old.expect("edited window");
                        prior.count_superseded(turn.table_work());
                        let realized = within(&prepared.next.site.frames, scope, |scope| {
                            prepared.next.realize(
                                prepared.next.children()?,
                                &old.list,
                                &self.program,
                                p,
                                scope,
                                self.changed,
                                &old.live,
                                writes,
                                prepared.enclosing_changed,
                                budget.remaining(),
                            )
                        })?;
                        (prepared.next.site.region, Pending::Edit(prepared, realized))
                    }
                    Some(Pending::New(window, _)) => {
                        let site = window.list.site;
                        let frames = site.frames.clone();
                        let region = site.region;
                        let mut live = Instances::default();
                        let (nodes, list) = within(&frames, scope, |scope| {
                            List::new(
                                site,
                                &self.program,
                                p,
                                scope,
                                &Instances::default(),
                                writes,
                                &mut live,
                                budget.remaining(),
                            )
                        })?;
                        (region, Pending::New(Window { list, live }, nodes))
                    }
                    kept => {
                        let site = match &kept {
                            Some(Pending::Kept(_, site)) => site.as_ref(),
                            _ => None,
                        };
                        let region = old.expect("retained window").list.site.region;
                        (
                            region,
                            self.prepare_kept(id, site, p, scope, writes, budget.remaining())?,
                        )
                    }
                };
                budget.charge(change.bytes(), region)?;
                pending.insert(id, change);
            }
        }
    }

    pub(in crate::state) fn preserve(&mut self, prepared: Ready) {
        self.preserved = Some(
            prepared
                .pending
                .into_iter()
                .map(|(id, change)| {
                    let path = match &change {
                        Pending::New(window, _) => &window.list.site.node,
                        Pending::Edit(prepared, _) => &prepared.next.site.node,
                        Pending::Kept(..) => {
                            &self.windows.get(id).expect("kept window").list.site.node
                        }
                    };
                    (path.clone(), change)
                })
                .collect(),
        );
        self.begin();
    }

    pub(in crate::state) fn place(
        &mut self,
        turn: &mut Turn<'_>,
        parent: SlotId,
        nodes: Vec<Node<Value>>,
        old: &Instances<Value>,
        live: &mut Instances<Value>,
        siblings: Option<&tree::Siblings>,
    ) -> Result<(), CoreFault> {
        if !self.placed("", parent) {
            tree::reconcile_with(
                siblings,
                turn,
                parent,
                nodes,
                old,
                live,
                Value::text,
                crate::held,
                self.program.publish,
                |key, id| self.placed(key, id),
            )?;
        }
        Ok(())
    }

    pub(in crate::state) fn stage(
        mut self,
        whole: bool,
        p: &Plan,
        turn: &mut Turn<'_>,
        scope: &mut dyn Scope,
    ) -> Result<Changes, rows::Failure> {
        let ready = self.ready(whole, p, turn, scope, None)?;
        self.stage_ready(ready, turn)
    }

    pub(in crate::state) fn ready(
        &mut self,
        whole: bool,
        p: &Plan,
        turn: &Turn<'_>,
        scope: &mut dyn Scope,
        change: Option<&super::super::RegionChange>,
    ) -> Result<Ready, rows::Failure> {
        let windows = self.windows;
        let retired: BTreeSet<_> = if whole {
            windows
                .registry
                .mounted
                .iter()
                .map(|(key, _)| slot(key))
                .filter(|id| {
                    !self.landing.placed.contains_key(id) && !self.landing.retained.contains(id)
                })
                .collect()
        } else {
            self.landing
                .replaced
                .iter()
                .copied()
                .filter(|id| turn.collection(*id).is_none())
                .collect()
        };
        let mut budget = self.landing.budget;
        if !whole {
            for &id in &retired {
                if let Some(previous) = self.landing.scheduled.remove(&id) {
                    budget.uncharge(previous.bytes());
                }
                if !self.landing.released.contains(&id) {
                    budget.uncharge(windows.get(id).expect("retired port").list.bytes);
                }
            }
        }
        let mut pending = core::mem::take(&mut self.landing.scheduled);
        for (id, path) in core::mem::take(&mut self.landing.placed) {
            let change = self
                .landing
                .found
                .remove(&path)
                .ok_or(CoreFault::InvalidPlan)?;
            pending.insert(id, change);
        }
        if whole && !self.landing.found.is_empty() {
            return Err(CoreFault::InvalidPlan.into());
        }
        if !whole {
            self.landing.retiring.extend(&retired);
            let remaining = match self.earlier.take() {
                Some(ordered) => ordered,
                None => self.order_affected(turn)?,
            };
            for (_, id) in remaining {
                turn.table_work()
                    .count(|count| count.port_schedule_entries += 1);
                if retired.contains(&id) || pending.contains_key(&id) {
                    continue;
                }
                let change =
                    self.prepare_kept(id, None, p, scope, self.writes, budget.remaining())?;
                let region = windows.get(id).expect("affected window").list.site.region;
                budget.charge(change.bytes(), region)?;
                pending.insert(id, change);
            }
        }
        let (kept, patch) = match change {
            Some(super::super::RegionChange::Whole { rows, .. }) => {
                (rows.as_ref().map(|(_, kept)| kept.as_ref()), None)
            }
            Some(super::super::RegionChange::Rows(patch)) => (self.kept, Some(patch.as_ref())),
            _ => (self.kept, None),
        };
        let selection = crate::tabs::WindowSelection {
            program: self.program.program,
            plan: p,
            windows,
            kept,
            patch,
            outer: self.landing.panels.as_ref(),
        };
        // An outer change, a retired window, or a change to a cell the last selection read
        // while a panel waits can each leave a waiting panel unheld: the selection runs
        // over the windows' rows as they stand.
        let mut selection_cells = None;
        let openings = if !whole || change.is_some() {
            let read = !windows.selection_cells.is_disjoint(self.changed) && windows.waits();
            #[cfg(test)]
            let read = read && !windows.forget_cells;
            let force = whole || change.is_some() || !retired.is_empty() || read;
            let (budget, pending) = (&mut budget, &mut pending);
            let cells = &mut selection_cells;
            self.open_window_panels(p, turn, scope, selection, force, budget, pending, cells)?
        } else {
            LocalWrites::new()
        };
        Ok(Ready {
            pending,
            retired,
            budget,
            openings,
            selection_cells,
        })
    }

    pub(in crate::state) fn stage_ready(
        self,
        ready: Ready,
        turn: &mut Turn<'_>,
    ) -> Result<Changes, rows::Failure> {
        let Ready {
            pending,
            retired,
            budget,
            openings,
            selection_cells,
        } = ready;
        assert!(
            openings.is_empty(),
            "selected enclosing panels must be staged"
        );
        let windows = self.windows;
        let mut result = Changes::default();
        let mut mounted = BTreeMap::new();
        for (id, change) in pending {
            turn.table_work().count(|count| count.ports_visited += 1);
            match change {
                Pending::Kept(_, None) => {}
                Pending::Kept(_, Some(site)) => result.sites.push((id, site)),
                Pending::New(mut window, nodes) => {
                    turn.table_work().count(|count| {
                        count.keys_compared += window.list.len() as u64;
                        count.rows_rendered += window
                            .list
                            .mounted
                            .iter()
                            .filter(|m| matches!(m.child, Child::Row(_)))
                            .count() as u64;
                    });
                    if turn.collection(id).is_none() {
                        tree::attach(turn, id)?;
                    }
                    tree::reconcile(
                        turn,
                        id,
                        nodes,
                        &Instances::default(),
                        &mut window.live,
                        Value::text,
                        crate::held,
                        self.program.publish,
                    )?;
                    window.list.prime(turn, id);
                    mounted.insert(id, window);
                }
                Pending::Edit(pending, realized) => {
                    let old = windows.get(id).ok_or(CoreFault::InvalidPlan)?;
                    let patch =
                        pending.place(realized, &old.list, &self.program, turn, id, &old.live)?;
                    result.edited.push((id, patch));
                }
            }
        }
        if !mounted.is_empty() || !retired.is_empty() {
            let mut registry = windows.registry.clone();
            #[cfg(test)]
            if windows.copy_port_indexes {
                registry = seeds::registry(&registry, turn.table_work());
            }
            for id in retired {
                let old = &windows.get(id).expect("retired window").list;
                result
                    .reads
                    .change(windows, id, Some(old), None, turn.table_work());
                registry.remove(id, &old.site.node, turn.table_work());
            }
            for (id, window) in mounted {
                result
                    .reads
                    .change(windows, id, None, Some(&window.list), turn.table_work());
                registry.insert(id, window, turn.table_work());
            }
            result.registry = Some(registry);
        }
        for (id, patch) in &result.edited {
            result.reads.change(
                windows,
                *id,
                windows.get(*id).map(|w| &w.list),
                Some(&patch.list),
                turn.table_work(),
            );
        }
        result.budget = (budget != windows.budget).then_some(budget);
        result.panels = self.landing.panels;
        result.selection_cells = selection_cells;
        Ok(result)
    }
}

pub(in crate::state) struct Ready {
    budget: Budget,
    pending: BTreeMap<SlotId, Pending>,
    retired: BTreeSet<SlotId>,
    pub(in crate::state) openings: LocalWrites<Value>,
    /// The cells the selection read, where it ran.
    pub(in crate::state) selection_cells: Option<BTreeSet<usize>>,
}

pub(super) struct Window {
    pub(super) list: List,
    pub(super) live: Instances<Value>,
}

fn slot_key(id: SlotId) -> u64 {
    u64::from(id.slot) << 32 | u64::from(id.generation)
}

fn slot(key: u64) -> SlotId {
    SlotId {
        slot: (key >> 32) as u32,
        generation: key as u32,
    }
}

/// The registry's candidate shares the old roots and copies only edited paths.
#[derive(Clone, Default)]
struct Registry {
    mounted: Directory<Rc<Window>>,
    /// Each mounted window's node path.
    paths: Ordered<Rc<str>, SlotId>,
}

impl Registry {
    fn find(&self, path: &str) -> Option<SlotId> {
        self.paths.get(path).copied()
    }

    fn insert(&mut self, id: SlotId, window: Window, work: &exact_core::table_work::TableWork) {
        work.count(|count| count.port_registry_entries += 2);
        self.paths
            .insert(Rc::from(window.list.site.node.as_str()), id);
        self.mounted.put(slot_key(id), Rc::new(window));
    }

    fn remove(&mut self, id: SlotId, path: &str, work: &exact_core::table_work::TableWork) {
        work.count(|count| count.port_registry_entries += 2);
        let held = self.paths.get(path).copied();
        assert_eq!(held, Some(id), "a retired window's path");
        self.paths.remove(path);
        self.mounted.remove(slot_key(id));
    }
}

#[derive(Default)]
pub(crate) struct Windows {
    regions: BTreeSet<u32>,
    registry: Registry,
    readers: Vec<Directory<()>>,
    pub(super) budget: Budget,
    pub(crate) panels: Option<crate::tabs::Facts>,
    pub(super) select: Option<crate::tabs::WindowLink>,
    /// The cells the last selection over the windows read.
    selection_cells: BTreeSet<usize>,
    #[cfg(test)]
    pub(super) scan_ports: bool,
    #[cfg(test)]
    pub(super) copy_port_indexes: bool,
    #[cfg(test)]
    pub(super) rescan_schedule: bool,
    /// Seed: a whole render previews every row of a window under tabs.
    #[cfg(test)]
    pub(crate) preview_panels: bool,
    /// The rows whole renders previewed for the selection.
    #[cfg(test)]
    pub(crate) previewed: core::cell::Cell<usize>,
    /// Seed: the windows' selection runs again on no cell it read.
    #[cfg(test)]
    pub(crate) forget_cells: bool,
    /// Seed: subscription staging reads every measured cell.
    #[cfg(test)]
    pub(super) scan_measured: bool,
}

impl Windows {
    /// Whether a panel the windows' selection reads waits: one outside the windows, or one
    /// in a mounted window row.
    pub(crate) fn waits(&self) -> bool {
        let waits = |facts: Option<&crate::tabs::Facts>| facts.is_some_and(|f| f.waits());
        waits(self.panels.as_ref())
            || (self.registry.mounted.iter()).any(|(_, w)| {
                w.list
                    .mounted
                    .iter()
                    .any(|m| waits(m.facts.panels.as_deref()))
            })
    }

    #[cfg(test)]
    pub(in crate::state) fn charges(&self) -> (usize, usize) {
        (self.budget.outer, self.budget.windows)
    }

    #[cfg(test)]
    pub(super) fn index_entries(&self, id: SlotId, cell: usize) -> [*const (); 3] {
        let window = self.registry.mounted.get(slot_key(id)).unwrap();
        let path = self.registry.paths.get_key_value(&*window.list.site.node);
        [
            core::ptr::from_ref(window).cast(),
            Rc::as_ptr(path.unwrap().0).cast(),
            core::ptr::from_ref(self.readers[cell].get(slot_key(id)).unwrap()).cast(),
        ]
    }

    pub(in crate::state) fn new(
        regions: BTreeSet<u32>,
        sources: usize,
        select: Option<crate::tabs::WindowLink>,
    ) -> Self {
        Self {
            regions,
            readers: vec![Directory::default(); sources],
            select,
            ..Self::default()
        }
    }

    pub(in crate::state) fn sites<'a>(
        &'a self,
        program: rows::Program<'a>,
        changed: &'a BTreeSet<usize>,
        writes: &'a LocalWrites<Value>,
        kept: Option<&'a dyn Any>,
    ) -> Sites<'a> {
        Sites {
            windows: self,
            program,
            changed,
            writes,
            kept,
            landing: Landing {
                budget: self.budget,
                ..Landing::default()
            },
            wanted: BTreeSet::new(),
            earlier: None,
            preserved: None,
        }
    }

    fn write_owner(&self, address: &str) -> Option<SlotId> {
        address
            .rmatch_indices("/0:")
            .find_map(|(at, _)| self.registry.find(&address[..at]))
    }

    // Even a previously unread local can be read for the first time while
    // another write opens a panel or refreshes a window in this turn.
    pub(in crate::state) fn reads_changed(&self, changed: &BTreeSet<usize>) -> bool {
        !self.selection_cells.is_disjoint(changed)
            || changed
                .iter()
                .any(|&cell| self.readers.get(cell).is_some_and(|r| !r.is_empty()))
    }

    fn affected(
        &self,
        changed: &BTreeSet<usize>,
        writes: &LocalWrites<Value>,
        _work: &exact_core::table_work::TableWork,
    ) -> BTreeSet<SlotId> {
        #[cfg(test)]
        if self.scan_ports {
            return self
                .registry
                .mounted
                .iter()
                .filter_map(|(key, window)| {
                    _work.count(|count| count.ports_visited += 1);
                    let list = &window.list;
                    (list.reads_any(changed)
                        || writes.keys().any(|key| below(&list.site.node, key)))
                    .then_some(slot(key))
                })
                .collect();
        }
        changed
            .iter()
            .filter_map(|&cell| self.readers.get(cell))
            .flat_map(|readers| readers.iter().map(|(key, ())| slot(key)))
            .chain(
                writes
                    .keys()
                    .filter_map(|address| self.write_owner(address)),
            )
            .collect()
    }

    pub(super) fn get(&self, id: SlotId) -> Option<&Window> {
        self.registry.mounted.get(slot_key(id)).map(Rc::as_ref)
    }

    pub(super) fn mounted_slots(&self) -> Vec<SlotId> {
        self.registry
            .mounted
            .iter()
            .map(|(key, _)| slot(key))
            .collect()
    }

    pub(super) fn slots(&self) -> impl Iterator<Item = SlotId> + '_ {
        self.registry.mounted.iter().map(|(key, _)| slot(key))
    }

    pub(super) fn get_mut(&mut self, id: SlotId) -> Option<&mut Window> {
        Rc::get_mut(self.registry.mounted.get_mut(slot_key(id))?)
    }

    pub(crate) fn row_panel_facts(&self, path: &str) -> Option<Vec<&crate::tabs::Facts>> {
        Some(self.get(self.registry.find(path)?)?.list.panel_facts())
    }

    fn owner(&self, core: &CoreSession, mut id: SlotId) -> Option<&Window> {
        if self.registry.mounted.is_empty() {
            return None;
        }
        while let Some(parent) = core.layout_output(id)?.parent {
            if let Some(window) = self.get(parent) {
                return Some(window);
            }
            id = parent;
        }
        None
    }

    pub(crate) fn generation(&self, core: &CoreSession, id: SlotId) -> Option<u32> {
        self.owner(core, id)?.list.mounts.live.get(&id).copied()
    }

    pub(in crate::state) fn instances(
        &self,
        core: &CoreSession,
        id: SlotId,
    ) -> Option<&Instances<Value>> {
        Some(&self.owner(core, id)?.live)
    }

    #[cfg(debug_assertions)]
    pub(in crate::state) fn describe(&self, out: &mut String) {
        for (_, window) in self.registry.mounted.iter() {
            (FNS.describe)(&window.list, out);
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Budget {
    outer: usize,
    windows: usize,
}

impl Budget {
    pub(super) fn remaining(self) -> usize {
        self.remaining_for_outer().saturating_sub(self.outer)
    }

    fn remaining_for_outer(self) -> usize {
        MAX_STRING.saturating_sub(self.windows)
    }
    pub(super) fn remove(&mut self, old: usize) -> Result<(), CoreFault> {
        self.windows = self
            .windows
            .checked_sub(old)
            .ok_or(CoreFault::IntegerOverflow)?;
        Ok(())
    }

    fn uncharge(&mut self, bytes: usize) {
        self.remove(bytes).expect("previous window charge");
    }

    pub(super) fn charge(&mut self, bytes: usize, region: u32) -> Result<(), Trap> {
        self.windows = self.windows.saturating_add(bytes);
        self.check(region)
    }

    fn check(&self, region: u32) -> Result<(), Trap> {
        if self.outer.saturating_add(self.windows) > exact_plan::strings::MAX_STRING {
            return Err(Trap::ValueTooLarge { pc: 0 }.at(ReadSite::Region(region)));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Subscriptions(BTreeMap<usize, Directory<()>>);

impl Subscriptions {
    pub(super) fn change(
        &mut self,
        windows: &Windows,
        id: SlotId,
        old: Option<&List>,
        new: Option<&List>,
        work: &exact_core::table_work::TableWork,
    ) {
        // The cells either list holds outside its measurements, and the measured cells that
        // came or went since `old`: a measurement history that did not change is not read.
        let mut cells = BTreeSet::new();
        for list in [old, new].into_iter().flatten() {
            cells.extend(&list.subject);
            if let Some(reader) = &list.options.follow_reader {
                cells.extend(&reader.reads);
            }
            cells.extend(&list.body_reads);
        }
        #[cfg(test)]
        let delta = !windows.scan_measured;
        #[cfg(not(test))]
        let delta = true;
        match (old, new) {
            (Some(_), Some(list)) if delta && !list.measured_reads.reset => {
                cells.extend(&list.measured_reads.toggled);
            }
            _ => {
                for list in [old, new].into_iter().flatten() {
                    cells.extend(list.measured_reads.cells.iter().map(|(c, _)| c as usize));
                }
            }
        }
        work.count(|count| count.port_subscriber_cells += cells.len() as u64);
        let holds = |list: Option<&List>, cell| list.is_some_and(|l| l.subscribes(cell));
        let changed = cells
            .into_iter()
            .filter(|&cell| holds(old, cell) != holds(new, cell));
        for cell in changed {
            // Owned slots share the source numbering but are delivered by address.
            let Some(current) = windows.readers.get(cell) else {
                continue;
            };
            let readers = self.0.entry(cell).or_insert_with(|| {
                #[cfg(test)]
                if windows.copy_port_indexes {
                    return seeds::subscribers(current, work);
                }
                current.clone()
            });
            work.count(|count| count.port_subscriber_entries += 1);
            if holds(new, cell) {
                readers.put(slot_key(id), ());
            } else {
                readers.remove(slot_key(id));
            }
        }
    }

    pub(super) fn install(self, windows: &mut Windows) {
        for (cell, readers) in self.0 {
            windows.readers[cell] = readers;
        }
    }
}

#[derive(Default)]
pub(in crate::state) struct Changes {
    registry: Option<Registry>,
    reads: Subscriptions,
    edited: Vec<(SlotId, Patch)>,
    sites: Vec<(SlotId, SoleSite)>,
    budget: Option<Budget>,
    panels: Option<crate::tabs::Facts>,
    selection_cells: Option<BTreeSet<usize>>,
}

impl Changes {
    pub(super) fn edited_list(&mut self, id: SlotId) -> &mut List {
        &mut self
            .edited
            .iter_mut()
            .find(|(owner, _)| *owner == id)
            .expect("staged window feedback")
            .1
            .list
    }

    pub(in crate::state) fn is_empty(&self) -> bool {
        self.registry.is_none()
            && self.edited.is_empty()
            && self.sites.is_empty()
            && self.budget.is_none()
            && self.panels.is_none()
    }

    pub(in crate::state) fn install(self, windows: &mut Windows) {
        if let Some(budget) = self.budget {
            windows.budget = budget;
        }
        if let Some(panels) = self.panels {
            windows.panels = Some(panels);
        }
        if let Some(cells) = self.selection_cells {
            windows.selection_cells = cells;
        }
        if let Some(registry) = self.registry {
            windows.registry = registry;
        }
        self.reads.install(windows);
        for (id, site) in self.sites {
            windows.get_mut(id).expect("retained window").list.site = site;
        }
        for (id, patch) in self.edited {
            let window = windows.get_mut(id).expect("retained window");
            patch.install(&mut window.list, &mut window.live);
        }
    }
}

#[cfg(test)]
mod seeds {
    use super::*;
    use exact_core::table_work::TableWork;
    pub(super) fn registry(previous: &Registry, work: &TableWork) -> Registry {
        let mut next = Registry::default();
        for (key, window) in previous.mounted.iter() {
            next.mounted.put(key, window.clone());
            work.count(|count| count.port_registry_entries += 1);
        }
        for (path, id) in previous.paths.iter() {
            next.paths.insert(Rc::from(&**path), *id);
            work.count(|count| count.port_registry_entries += 1);
        }
        next
    }

    pub(super) fn subscribers(previous: &Directory<()>, work: &TableWork) -> Directory<()> {
        let mut next = Directory::default();
        for (key, ()) in previous.iter() {
            next.put(key, ());
            work.count(|count| count.port_subscriber_entries += 1);
        }
        next
    }
}

#[cfg(test)]
impl<const DATA: bool, const SELECT: u32> crate::state::Session<DATA, SELECT> {
    /// Seed: whole renders preview every row of a window under tabs.
    pub(crate) fn preview_window_panels(&mut self) {
        let region = self.state.as_mut().unwrap().region.as_mut().unwrap();
        let payload = region.program.downcast_mut::<Payload>().unwrap();
        payload.windows.preview_panels = true;
    }

    /// Seed: the windows' selection runs again on no cell it read.
    pub(crate) fn forget_selection_cells(&mut self) {
        let region = self.state.as_mut().unwrap().region.as_mut().unwrap();
        let payload = region.program.downcast_mut::<Payload>().unwrap();
        payload.windows.forget_cells = true;
    }

    /// The window rows whole renders have previewed for the selection.
    pub(crate) fn window_previews(&self) -> usize {
        let region = self.state.as_ref().unwrap().region.as_ref().unwrap();
        let payload = region.program.downcast_ref::<Payload>().unwrap();
        payload.windows.previewed.get()
    }
}
