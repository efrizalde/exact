//! Compiled-once component helper lookups and validator (`LLP 1243.002` D1).

use super::{
    ActionsId, ArmsId, ComponentDefFramesRow, ComponentDefsId, ComponentUseFramesRow,
    ComponentUsesId, ComponentUsesRow, NodesId, NodesRow, Plan, PlanError, RegionsId,
    MAX_SITE_DEPTH,
};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::{vec, vec::Vec};

impl Plan {
    /// Whether `region` is a synthetic arm carrier for a component def or a component use's
    /// slot fill (`LLP 1243.002` D1).
    pub fn is_component_region(&self, region: RegionsId) -> bool {
        self.component_defs
            .iter()
            .any(|d| self.arm(d.arm).region == region)
            || self.component_use_frames.iter().any(|uf| {
                uf.slot_arm
                    .is_some_and(|arm| self.arm(arm).region == region)
            })
    }

    /// Mark every synthetic region once for a pass over a validated plan.
    pub fn component_regions(&self) -> Vec<bool> {
        let mut regions = vec![false; self.regions.len()];
        let bodies = self.component_defs.iter().map(|d| d.arm);
        let fills = self.component_use_frames.iter().filter_map(|f| f.slot_arm);
        for arm in bodies.chain(fills) {
            regions[self.arm(arm).region.0 as usize] = true;
        }
        regions
    }

    /// Identify definition arms separately from other arms in a carrier region.
    pub fn component_bodies(&self) -> Vec<bool> {
        let mut bodies = vec![false; self.arms.len()];
        for def in &self.component_defs {
            bodies[def.arm.0 as usize] = true;
        }
        bodies
    }

    /// Resolve declaration parents for a batch of nodes in this validated plan.
    /// Definitions can share an arm. Use the first definition even when it has
    /// no calls, and the first call to that definition in plan order.
    pub fn layout_parents(&self) -> impl Fn(&NodesRow) -> Option<NodesId> + '_ {
        let mut by_arm = Vec::new();
        if !self.component_defs.is_empty() {
            let mut first = vec![None; self.component_defs.len()];
            for caller in self.component_uses.iter().rev() {
                first[caller.def.0 as usize] = Some(caller);
            }
            by_arm.resize(self.arms.len(), None);
            for (def, caller) in self.component_defs.iter().zip(first).rev() {
                by_arm[def.arm.0 as usize] = caller;
            }
        }
        move |node| self.declaration_parent(node, |id| by_arm.get(id.0 as usize).copied().flatten())
    }

    /// Resolve a single declaration without allocating a batch index.
    pub fn layout_parent(&self, node: &NodesRow) -> Option<NodesId> {
        self.declaration_parent(node, |id| {
            let def = self.component_defs.iter().position(|d| d.arm == id)?;
            self.component_uses.iter().find(|u| u.def.0 as usize == def)
        })
    }

    fn declaration_parent<'p>(
        &'p self,
        node: &NodesRow,
        caller: impl Fn(ArmsId) -> Option<&'p ComponentUsesRow>,
    ) -> Option<NodesId> {
        let (mut parent, mut arm) = (node.parent, node.arm);
        while parent.is_none() {
            let id = arm?;
            let region = self.region(self.arm(id).region);
            // Validation requires both body and fill carriers to be roots.
            // Only a body can continue into a caller.
            (parent, arm) = if region.parent.is_none() && region.arm.is_none() {
                let site = caller(id)?;
                (site.parent, site.arm)
            } else {
                (region.parent, region.arm)
            };
        }
        parent
    }

    /// If `action` is an action-prop placeholder of a framed component def, return `(def, index)`.
    pub fn component_action_prop(&self, action: ActionsId) -> Option<(ComponentDefsId, u32)> {
        self.component_def_frames.iter().find_map(|df| {
            let k = action.0.checked_sub(df.action_props.start)?;
            (k < df.action_props.len).then_some((df.def, k))
        })
    }

    /// Whether a press handler accepts the optional mouse record.
    pub fn takes_mouse_record(&self) -> bool {
        self.takes_event_record(super::EventKind::Press, 0)
    }

    /// Follow action props through component uses, counting the event's scalar arguments.
    /// Only the shortest bound prefix for each action can expose a trailing parameter.
    pub fn takes_event_record(&self, event: super::EventKind, scalars: u32) -> bool {
        let mut pending: Vec<_> = self
            .handlers
            .iter()
            .filter(|h| h.event == event)
            .map(|h| (h.action, h.args.len.saturating_add(scalars)))
            .collect();
        let mut seen = BTreeMap::new();
        while let Some((action, bound)) = pending.pop() {
            if seen.get(&action.0).is_some_and(|&prior| prior <= bound) {
                continue;
            }
            seen.insert(action.0, bound);
            if let Some((def, slot)) = self.component_action_prop(action) {
                for frame in self.component_use_frames.iter() {
                    if self.component_use(frame.use_id).def == def {
                        if let Some(id) = frame.action_args.iter().nth(slot as usize) {
                            let arg = self.component_use_action(id);
                            pending.push((arg.target, bound.saturating_add(arg.curried.len)));
                        }
                    }
                }
            } else if self.action(action).params.len > bound {
                return true;
            }
        }
        false
    }

    /// Look up the [`ComponentDefFramesRow`] for `def`, if `def` is framed.
    pub fn def_frame(&self, def: ComponentDefsId) -> Option<&ComponentDefFramesRow> {
        self.component_def_frames.iter().find(|df| df.def == def)
    }

    /// Look up the [`ComponentUseFramesRow`] for `use_id`, if any.
    pub fn use_frame(&self, use_id: ComponentUsesId) -> Option<&ComponentUseFramesRow> {
        self.component_use_frames
            .iter()
            .find(|uf| uf.use_id == use_id)
    }

    /// If `derive` is a value-prop placeholder of a compiled component def, return `(def, index)`.
    pub fn component_prop(&self, derive: u32) -> Option<(ComponentDefsId, u32)> {
        self.component_defs.iter().enumerate().find_map(|(i, d)| {
            let k = derive.checked_sub(d.props.start)?;
            (k < d.props.len).then_some((ComponentDefsId(i as u32), k))
        })
    }

    pub(crate) fn validate_components(&self) -> Result<(), PlanError> {
        let bad = |table, row, field| PlanError::BadReference {
            table,
            row: row as u32,
            field,
        };
        for (i, d) in self.component_defs.iter().enumerate() {
            if d.props
                .iter()
                .any(|p| !self.derive(p).unsettled || self.derive(p).owner != Some(d.arm))
            {
                return Err(bad("component_defs", i, "props"));
            }
        }
        // Determine whether this plan uses Slice-B framed component tables (which allow
        // nested DAG `component_uses` up to depth 16 and `component_slots`).
        let framed = self.uses_frames_format();
        for (i, d) in self.component_defs.iter().enumerate() {
            let region = self.region(self.arm(d.arm).region);
            if region.parent.is_some() || region.arm.is_some() {
                return Err(bad("component_defs", i, "arm"));
            }
        }
        // Map carrier region -> ComponentDefsId for O(1) DAG edge collection,
        // and slot_arm region -> owning `component_uses` row so `component_slots`
        // inside a nested use's `slot_arm` walk back up to the enclosing `def`.
        let mut carrier_to_def = BTreeMap::new();
        for (i, d) in self.component_defs.iter().enumerate() {
            carrier_to_def.insert(self.arm(d.arm).region, ComponentDefsId(i as u32));
        }
        let mut slot_region_to_use = BTreeMap::new();
        for (i, uf) in self.component_use_frames.iter().enumerate() {
            if let Some(arm) = uf.slot_arm {
                let region_id = self.arm(arm).region;
                let region = self.region(region_id);
                if region.parent.is_some() || region.arm.is_some() {
                    return Err(bad("component_use_frames", i, "slot_arm"));
                }
                slot_region_to_use.insert(region_id, uf.use_id);
            }
        }
        let mut def_edges: Vec<Vec<usize>> = vec![Vec::new(); self.component_defs.len()];
        for (i, u) in self.component_uses.iter().enumerate() {
            if u.args.len != self.component_def(u.def).props.len {
                return Err(bad("component_uses", i, "args"));
            }
            let (mut node, mut arm) = (u.parent, u.arm);
            let mut enclosing_def = None;
            let mut visited_slot_regions = BTreeSet::new();
            let mut steps = 0usize;
            loop {
                if steps > MAX_SITE_DEPTH {
                    return Err(bad("component_uses", i, "arm"));
                }
                steps += 1;
                if let Some(n) = node {
                    (node, arm) = (self.node(n).parent, self.node(n).arm);
                } else if let Some(a) = arm {
                    let region = self.arm(a).region;
                    if let Some(&owner_def) = carrier_to_def.get(&region) {
                        if !framed {
                            return Err(bad("component_uses", i, "arm"));
                        }
                        enclosing_def = Some(owner_def);
                        break;
                    }
                    if let Some(&owner_use) = slot_region_to_use.get(&region) {
                        if !visited_slot_regions.insert(region) {
                            return Err(bad("component_uses", i, "arm"));
                        }
                        let parent_u = self.component_use(owner_use);
                        (node, arm) = (parent_u.parent, parent_u.arm);
                        continue;
                    }
                    (node, arm) = (self.region(region).parent, self.region(region).arm);
                } else {
                    break;
                }
            }
            if let Some(parent_def) = enclosing_def {
                def_edges[parent_def.0 as usize].push(u.def.0 as usize);
            }
        }
        if framed {
            // 3-color iterative DFS checking acyclicity and max nesting depth <= 16 (`LLP 1243.002` D1).
            const MAX_COMPONENT_DEPTH: usize = 16;
            let n = self.component_defs.len();
            let mut color = vec![0u8; n];
            let mut depth = vec![0usize; n];
            for start in 0..n {
                if color[start] != 0 {
                    continue;
                }
                let mut stack = vec![(start, 0usize, 1usize)];
                color[start] = 1;
                while let Some((u, edge_idx, best)) = stack.last_mut() {
                    let u = *u;
                    if *edge_idx == def_edges[u].len() {
                        depth[u] = *best;
                        color[u] = 2;
                        let finished = *best;
                        stack.pop();
                        if let Some((parent, _, parent_best)) = stack.last_mut() {
                            let d = finished + 1;
                            if d > MAX_COMPONENT_DEPTH {
                                return Err(bad("component_defs", *parent, "arm"));
                            }
                            if d > *parent_best {
                                *parent_best = d;
                            }
                        }
                        continue;
                    }
                    let v = def_edges[u][*edge_idx];
                    *edge_idx += 1;
                    match color[v] {
                        1 => return Err(bad("component_defs", v, "arm")),
                        2 => {
                            let d = depth[v] + 1;
                            if d > MAX_COMPONENT_DEPTH {
                                return Err(bad("component_defs", u, "arm"));
                            }
                            if d > *best {
                                *best = d;
                            }
                        }
                        _ => {
                            if stack.len() >= MAX_COMPONENT_DEPTH {
                                return Err(bad("component_defs", u, "arm"));
                            }
                            color[v] = 1;
                            stack.push((v, 0, 1));
                        }
                    }
                }
            }
            for (i, df) in self.component_def_frames.iter().enumerate() {
                let def_arm = self.component_def(df.def).arm;
                if df.slots.iter().any(|s| self.slot(s).owner != Some(def_arm)) {
                    return Err(bad("component_def_frames", i, "slots"));
                }
            }
            // As in def_frame, the first frame determines the arity.
            let mut arity = vec![0; self.component_defs.len()];
            for frame in self.component_def_frames.iter().rev() {
                arity[frame.def.0 as usize] = frame.action_props.len;
            }
            for (i, uf) in self.component_use_frames.iter().enumerate() {
                let u = self.component_use(uf.use_id);
                if uf.action_args.len != arity[u.def.0 as usize] {
                    return Err(bad("component_use_frames", i, "action_args"));
                }
            }
            for (i, sl) in self.component_slots.iter().enumerate() {
                let def_arm = self.component_def(sl.def).arm;
                let def_region = self.arm(def_arm).region;
                let (mut node, mut arm) = (sl.parent, sl.arm);
                let mut inside_def = false;
                let mut visited_slot_regions = BTreeSet::new();
                let mut steps = 0usize;
                loop {
                    if steps > MAX_SITE_DEPTH {
                        return Err(bad("component_slots", i, "def"));
                    }
                    steps += 1;
                    if let Some(n) = node {
                        (node, arm) = (self.node(n).parent, self.node(n).arm);
                    } else if let Some(a) = arm {
                        let region = self.arm(a).region;
                        if region == def_region {
                            inside_def = true;
                            break;
                        }
                        if let Some(&owner_use) = slot_region_to_use.get(&region) {
                            if !visited_slot_regions.insert(region) {
                                return Err(bad("component_slots", i, "def"));
                            }
                            let parent_u = self.component_use(owner_use);
                            (node, arm) = (parent_u.parent, parent_u.arm);
                            continue;
                        }
                        (node, arm) = (self.region(region).parent, self.region(region).arm);
                    } else {
                        break;
                    }
                }
                if !inside_def {
                    return Err(bad("component_slots", i, "def"));
                }
            }
        }
        Ok(())
    }
}
