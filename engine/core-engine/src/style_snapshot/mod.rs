//! Runner-free development style, token, mode, region, and frame-evaluation snapshot
//! over a live [`CoreEngine`] session's committed state (LLP 1230 Wave 4B).
//!
//! Projects the authored plan against `CoreEngine`'s committed root slots, resources,
//! router, and clock using `exact-core-eval` + `exact-kernel` (`NodeArena`) so all 254
//! `StyleId` properties, logical-ancestor inheritance, platform control starts, `-exact-mode`
//! pins, per-row token provenance, active regions, and `SelectionTable::selection_program()`
//! evaluation work with zero `exact-runner` dependency and 0 B in release/product builds.

mod builder;
mod harness;
mod helpers;
mod index;
#[cfg(test)]
mod snapshot_tests;
use super::*;
use builder::{Builder, SharedFrames, SharedToken};
use exact_core_eval::{run, ResourcePart, Scope, Scratch, Step, Trap};
use exact_core_route::Routes;
use exact_kernel_style::style_tree::{StyleNodeRef, StyleOp as Op, StyleTree};
use exact_kernel_style::{NodeType, StyleId, StyleProps};
type ViewId = u32;
use exact_plan::{
    ArmsId, BindingKind, Code, ComponentUsesId, NodesId, Opcode, Plan, RegionKind, RegionsId,
    SlotsId, Value,
};
use exact_plan_kernel_helpers::bridge;
pub(crate) use helpers::row_keys_for;
use helpers::{parse_core_row_keys, static_resources, with_row_address};
pub use index::PlanIndex;
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

/// One lexical step along a mounted node's enclosing region path (matching `InstanceStep`).
#[derive(Clone, Debug, PartialEq)]
pub enum SsrInstanceStep {
    Row {
        region: RegionsId,
        key: Value,
    },
    Arm {
        region: RegionsId,
        arm: Option<usize>,
    },
}

/// One row of a virtualized `List` node projected for SSR.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SsrCollectionRow {
    pub index: usize,
    pub root: ViewId,
}

/// Virtualized `List` snapshot for SSR cold-window projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SsrCollection {
    pub count: usize,
    pub rows: Vec<SsrCollectionRow>,
}

/// Result of evaluating an expression with read tracking in [`DevStyleSnapshot::eval_tracking`].
#[derive(Clone, Debug)]
pub struct SsrEvalOutcome {
    pub value: Value,
    pub reads: Vec<(Opcode, u64)>,
}

/// One lexical frame active while evaluating bindings/selections for a mounted node.
#[derive(Debug)]
pub(crate) struct DevFrame {
    pub(super) kind: FrameKind,
    pub(super) slots: HashMap<u32, Value>,
}

#[derive(Debug)]
pub(super) enum FrameKind {
    When {
        region: u32,
        arm: usize,
    },
    Row {
        region: u32,
        item: Value,
        index: usize,
        key: String,
        key_value: Value,
    },
    Bound {
        region: u32,
        arm: usize,
        value: Value,
    },
    ComponentUse {
        carrier_region: u32,
        args: HashMap<u32, Code>,
        values: HashMap<u32, Value>,
    },
}

impl DevFrame {
    pub(super) fn new(kind: FrameKind) -> Self {
        Self {
            kind,
            slots: HashMap::new(),
        }
    }
}

/// Snapshot of committed session values used by [`DevScope`] during projection and `eval_at`.
pub(super) struct EvalState {
    pub(super) slots: Vec<Value>,
    resources: Vec<OnceCell<Option<Value>>>,
    pub(super) resource_is_placeholder: Vec<bool>,
    tail: HashMap<usize, [Value; 5]>,
    pub(super) pending_resources: Vec<bool>,
    pub(super) current_resources: Vec<bool>,
    pub(super) failed_resources: Vec<Option<String>>,
    pub(super) pending_mutations: Vec<bool>,
    pub(super) mutation_failures: Vec<Value>,
    pub(super) routes: Option<Rc<Routes>>,
    pub(super) now_ms: f64,
    pub(super) index: Rc<PlanIndex>,
    pub(super) cached_derives: RefCell<Vec<Option<Value>>>,
    scratch: RefCell<Scratch>,
}

impl EvalState {
    fn new(index: &Rc<PlanIndex>, routes: Option<Rc<Routes>>, now_ms: f64) -> Self {
        let plan = &index.plan;
        let n = plan.resources.len();
        Self {
            slots: vec![Value::Unit; plan.slots.len()],
            resources: (0..n).map(|_| OnceCell::new()).collect(),
            resource_is_placeholder: vec![false; n],
            pending_resources: vec![false; n],
            current_resources: vec![false; n],
            tail: HashMap::new(),
            failed_resources: vec![None; n],
            pending_mutations: vec![false; plan.mutations.len()],
            mutation_failures: vec![Value::NONE; plan.mutations.len()],
            routes,
            now_ms,
            index: Rc::clone(index),
            cached_derives: RefCell::new(vec![None; plan.derives.len()]),
            scratch: RefCell::new(Scratch::default()),
        }
    }

    fn load_static_resources(&mut self, mark_pending: bool) {
        let plan = &self.index.plan;
        let (values, placeholders) = static_resources(plan);
        self.resources = values.into_iter().map(OnceCell::from).collect();
        self.current_resources = if mark_pending {
            self.pending_resources = placeholders.clone();
            placeholders.iter().map(|p| !*p).collect()
        } else {
            let vp = exact_plan_analysis::viewport::SOURCE;
            plan.resources
                .iter()
                .map(|r| r.initial.len != 0 || plan.str(r.source) == vp)
                .collect()
        };
        self.resource_is_placeholder = placeholders;
    }

    fn init_slots(&mut self, include: impl Fn(usize, &exact_plan::SlotsRow) -> bool) {
        let plan = &self.index.plan;
        for (i, s) in plan.slots.iter().enumerate() {
            if s.init.len > 0 && include(i, s) {
                if let Ok(val) = self.eval_in(plan, s.init, &[]) {
                    self.slots[i] = val;
                }
            }
        }
    }

    fn resource(&self, i: usize) -> Option<&Value> {
        let plan = &self.index.plan;
        self.resources
            .get(i)?
            .get_or_init(|| Value::from_bytes(plan.bytes(plan.resources[i].initial)).ok())
            .as_ref()
    }

    pub(super) fn eval_in(
        &self,
        plan: &Plan,
        code: Code,
        frames: &[Rc<DevFrame>],
    ) -> Result<Value, String> {
        if let Some(value) = index::eval_literal(plan, code) {
            return Ok(value);
        }
        if let Some(value) = self.eval_lookup(plan, code, frames) {
            return Ok(value);
        }
        self.eval_program(plan, code, frames, None)
    }

    fn run_steps(
        &self,
        steps: &[Step],
        plan: &Plan,
        scope: &mut DevScope<'_>,
    ) -> Result<Value, Trap> {
        match self.scratch.try_borrow_mut() {
            Ok(mut vm) => vm.run(steps, plan, scope),
            Err(_) => run(steps, plan, scope),
        }
    }

    fn eval_program(
        &self,
        plan: &Plan,
        code: Code,
        frames: &[Rc<DevFrame>],
        tracked_reads: Option<&mut Vec<(Opcode, u64)>>,
    ) -> Result<Value, String> {
        let steps: Rc<[Step]> = if std::ptr::eq(plan, self.index.plan.as_ref()) {
            self.index.steps(code)?
        } else {
            exact_core_eval::lower(&plan.code_at(code))?.into()
        };
        let mut extra_derives = HashMap::new();
        let mut scope = DevScope {
            plan,
            state: self,
            frames,
            extra_derives: &mut extra_derives,
            tracked_reads,
        };
        self.run_steps(&steps, plan, &mut scope)
            .map_err(|e| format!("{e:?}"))
    }

    fn eval_lookup(&self, plan: &Plan, code: Code, frames: &[Rc<DevFrame>]) -> Option<Value> {
        if self.index.lookups.is_empty() || !std::ptr::eq(plan, self.index.plan.as_ref()) {
            return None;
        }
        let query = self.index.lookups.get(&(code.offset, code.len))?;
        let mut extra = HashMap::new();
        let mut scope = DevScope {
            plan,
            state: self,
            frames,
            extra_derives: &mut extra,
            tracked_reads: None,
        };
        if scope.component_arg_val(query.list_derive_id).is_some() {
            return None;
        }
        let key_val = self.run_steps(&query.key_steps, plan, &mut scope).ok()?;
        let list_val = scope.derive(query.list_derive_id, 0).ok()?;
        self.index.lookup(query, &list_val, key_val.as_str()?)
    }
}

struct DevScope<'a> {
    plan: &'a Plan,
    state: &'a EvalState,
    frames: &'a [Rc<DevFrame>],
    extra_derives: &'a mut HashMap<u32, Rc<[Step]>>,
    tracked_reads: Option<&'a mut Vec<(Opcode, u64)>>,
}

impl DevScope<'_> {
    fn frames(&self) -> impl Iterator<Item = &DevFrame> {
        self.frames.iter().rev().map(Rc::as_ref)
    }

    fn row_or_bound_frames(&self) -> impl Iterator<Item = &FrameKind> {
        self.frames().map(|f| &f.kind).filter(|k| {
            matches!(
                k,
                FrameKind::Row { .. } | FrameKind::Bound { .. } | FrameKind::When { .. }
            )
        })
    }

    fn component_arg(&self, derive_id: u32) -> Option<&exact_plan::Code> {
        self.frames().find_map(|frame| match &frame.kind {
            FrameKind::ComponentUse { args, .. } => args.get(&derive_id),
            _ => None,
        })
    }

    fn component_arg_val(&self, derive_id: u32) -> Option<&Value> {
        self.frames().find_map(|frame| match &frame.kind {
            FrameKind::ComponentUse { values, .. } => values.get(&derive_id),
            _ => None,
        })
    }
    fn frame_slot_val(&self, slot_id: u32) -> Option<&Value> {
        self.frames().find_map(|f| f.slots.get(&slot_id))
    }

    fn frame_at(&self, depth: u16, pc: usize) -> Result<&FrameKind, Trap> {
        self.row_or_bound_frames()
            .nth(depth as usize)
            .ok_or(Trap::BadScope { pc, depth })
    }
}

impl Scope for DevScope<'_> {
    fn component_prop(
        &mut self,
        _plan: &Plan,
        derive: u32,
        _pc: usize,
        _depth: usize,
    ) -> Result<Option<Value>, Trap> {
        Ok(self.component_arg_val(derive).cloned())
    }

    fn routes(&self) -> Option<&Routes> {
        self.state.routes.as_deref()
    }

    fn clock(&mut self) -> Option<f64> {
        Some(self.state.now_ms)
    }

    fn slot(&mut self, slot: SlotsId, pc: usize) -> Result<Value, Trap> {
        if let Some(reads) = &mut self.tracked_reads {
            reads.push((Opcode::LoadSlot, u64::from(slot.0)));
        }
        if let Some(v) = self.frame_slot_val(slot.0) {
            return Ok(v.clone());
        }
        self.state
            .slots
            .get(slot.0 as usize)
            .cloned()
            .ok_or(Trap::Malformed { pc })
    }

    fn derive(&mut self, index: u32, pc: usize) -> Result<Value, Trap> {
        if let Some(reads) = &mut self.tracked_reads {
            reads.push((Opcode::LoadDerive, u64::from(index)));
        }
        if let Some(v) = self.component_arg_val(index) {
            return Ok(v.clone());
        }
        let idx = index as usize;
        let same_plan = std::ptr::eq(self.plan, self.state.index.plan.as_ref());
        let d_row = self.plan.derives.get(idx).ok_or(Trap::Malformed { pc })?;
        let cache = if same_plan
            && self
                .state
                .index
                .is_const_derive
                .get(idx)
                .copied()
                .unwrap_or(false)
        {
            Some(&self.state.index.const_derives)
        } else if same_plan && d_row.owner.is_none() {
            Some(&self.state.cached_derives)
        } else {
            None
        };
        if let Some(Some(v)) = cache.and_then(|c| c.borrow().get(idx).cloned()) {
            return Ok(v);
        }
        let value = if let Some(found) = self.state.eval_lookup(self.plan, d_row.body, self.frames)
        {
            found
        } else {
            let steps = if let Some(s) = same_plan
                .then(|| self.state.index.derive_steps(idx))
                .flatten()
            {
                s
            } else if let Some(s) = self.extra_derives.get(&index) {
                s.clone()
            } else {
                let s: Rc<[Step]> = exact_core_eval::lower(&self.plan.code_at(d_row.body))
                    .map_err(|_| Trap::Malformed { pc })?
                    .into();
                self.extra_derives.insert(index, s.clone());
                s
            };
            // Track the derive as a single dependency of the caller.
            let mut inner = DevScope {
                plan: self.plan,
                state: self.state,
                frames: self.frames,
                extra_derives: self.extra_derives,
                tracked_reads: None,
            };
            run(&steps, self.plan, &mut inner)?
        };
        if let Some(c) = cache {
            if let Some(slot) = c.borrow_mut().get_mut(idx) {
                *slot = Some(value.clone());
            }
        }
        Ok(value)
    }

    fn resource(&mut self, index: u32, part: ResourcePart, _pc: usize) -> Result<Value, Trap> {
        if let Some(reads) = &mut self.tracked_reads {
            use ResourcePart as P;
            let op = match part {
                P::Value => Opcode::LoadResource,
                P::Pending => Opcode::PendingResource,
                P::Failed => Opcode::FailedResource,
                P::Current => Opcode::CurrentResource,
                P::HasMore => Opcode::HasMoreResource,
                P::Capped => Opcode::CappedResource,
                P::PendingMore => Opcode::PendingMoreResource,
                P::FailedMore => Opcode::FailedMoreResource,
                P::FailureMore => Opcode::FailureMoreResource,
            };
            reads.push((op, u64::from(index)));
        }
        let i = index as usize;
        let flag = |v: &[bool]| Ok(Value::Bool(v.get(i).copied().unwrap_or(false)));
        match part {
            ResourcePart::Value => Ok(self.state.resource(i).cloned().unwrap_or(Value::Unit)),
            ResourcePart::Current => flag(&self.state.current_resources),
            ResourcePart::Pending => flag(&self.state.pending_resources),
            ResourcePart::Failed => Ok(Value::Bool(
                self.state
                    .failed_resources
                    .get(i)
                    .is_some_and(Option::is_some),
            )),
            _ => {
                let cell = part as usize - ResourcePart::HasMore as usize;
                let default = matches!(part, ResourcePart::FailureMore)
                    .then_some(Value::NONE)
                    .unwrap_or(Value::Bool(false));
                Ok(self.state.tail.get(&i).map_or(default, |f| f[cell].clone()))
            }
        }
    }

    fn resource_failure(&mut self, index: usize, _pc: usize) -> Result<Value, Trap> {
        Ok(
            match self
                .state
                .failed_resources
                .get(index)
                .and_then(|v| v.as_deref())
            {
                Some(msg) => Value::some(Value::record(vec![
                    Value::str("error"),
                    Value::str(msg),
                    Value::str(""),
                ])),
                None => Value::NONE,
            },
        )
    }

    fn mutation(&mut self, index: usize, failed: bool, _pc: usize) -> Result<Value, Trap> {
        let b = if failed {
            self.state
                .mutation_failures
                .get(index)
                .is_some_and(|v| !matches!(v, Value::Option(None)))
        } else {
            self.state
                .pending_mutations
                .get(index)
                .copied()
                .unwrap_or(false)
        };
        Ok(Value::Bool(b))
    }

    fn mutation_failure(&mut self, index: usize, _pc: usize) -> Result<Value, Trap> {
        Ok(self
            .state
            .mutation_failures
            .get(index)
            .cloned()
            .unwrap_or(Value::NONE))
    }

    fn executable(&self, id: u32) -> Option<Rc<[Step]>> {
        let index = &self.state.index;
        if let Some(code) = self.component_arg(id) {
            return index.steps(*code).ok();
        }
        if std::ptr::eq(self.plan, index.plan.as_ref()) {
            return index.derive_steps(id as usize);
        }
        // A selection program can extend the mounted plan's bytecode pool.
        let body = self.plan.derives.get(id as usize)?.body;
        exact_core_eval::lower(&self.plan.code_at(body))
            .ok()
            .map(Into::into)
    }

    fn cut(&self, region: Option<u32>) -> Option<u16> {
        let mut depth = 0u16;
        for f in self.frames() {
            match &f.kind {
                FrameKind::ComponentUse { carrier_region, .. } => {
                    if region == Some(*carrier_region) {
                        return Some(depth);
                    }
                }
                FrameKind::When { region: r, .. }
                | FrameKind::Row { region: r, .. }
                | FrameKind::Bound { region: r, .. } => {
                    if region == Some(*r) {
                        return Some(depth);
                    }
                    depth = depth.checked_add(1)?;
                }
            }
        }
        region.is_none().then_some(depth)
    }

    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        match self.frame_at(depth, pc)? {
            FrameKind::Row { item, .. } => Ok(item.clone()),
            _ => Err(Trap::BadScope { pc, depth }),
        }
    }

    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        match self.frame_at(depth, pc)? {
            FrameKind::Row { index, .. } => Ok(Value::Number(*index as f64)),
            _ => Err(Trap::BadScope { pc, depth }),
        }
    }

    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        match self.frame_at(depth, pc)? {
            FrameKind::Bound { value, .. } => Ok(value.clone()),
            _ => Err(Trap::BadScope { pc, depth }),
        }
    }
}

/// Snapshot node id (matches the wire view id within [`DevStyleSnapshot`]).
pub type SsrViewId = ViewId;

/// Borrowed read-only node handle inside a [`DevStyleSnapshot`].
pub type SsrNode<'a> = StyleNodeRef<'a>;

enum NodeMapping {
    Identity(u32),
    Mapped(HashMap<Node, ViewId>, Vec<Option<Node>>),
}

impl NodeMapping {
    fn to_view(&self, node: Node) -> Option<ViewId> {
        match self {
            Self::Identity(max) => (1..=*max).contains(&node).then_some(node),
            Self::Mapped(c2k, _) => c2k.get(&node).copied(),
        }
    }

    fn to_core(&self, view: ViewId) -> Option<Node> {
        match self {
            Self::Identity(max) => (1..=*max).contains(&view).then_some(view),
            Self::Mapped(_, k2c) => k2c.get(view.checked_sub(1)? as usize).copied().flatten(),
        }
    }
}

/// Read-only development & SSR inspection snapshot over a live [`CoreEngine`] session or static [`Plan`].
pub struct DevStyleSnapshot {
    plan: Arc<Plan>,
    tree: StyleTree,
    mapping: NodeMapping,
    /// Dense table indexed by `(view - 1) as usize`.
    sites: Vec<(NodesId, SharedFrames)>,
    tokens: HashMap<(ViewId, StyleId), SharedToken>,
    /// Sparse non-zero mode tuples (`view_tuple_at` defaults to 0).
    tuples: HashMap<ViewId, u32>,
    collections: HashMap<ViewId, SsrCollection>,
    active_regions: BTreeSet<(RegionsId, usize, Option<ComponentUsesId>)>,
    viewport_dark: bool,
    journal: Vec<String>,
    eval: EvalState,
}

fn frames_to_steps(frames: &[Rc<DevFrame>]) -> Vec<SsrInstanceStep> {
    frames
        .iter()
        .filter_map(|f| match &f.kind {
            FrameKind::When { region, arm } | FrameKind::Bound { region, arm, .. } => {
                Some(SsrInstanceStep::Arm {
                    region: RegionsId(*region),
                    arm: Some(*arm),
                })
            }
            FrameKind::Row {
                region, key_value, ..
            } => Some(SsrInstanceStep::Row {
                region: RegionsId(*region),
                key: key_value.clone(),
            }),
            FrameKind::ComponentUse { .. } => None,
        })
        .collect()
}

impl DevStyleSnapshot {
    #[inline]
    fn site_entry(&self, view: ViewId) -> Option<&(NodesId, SharedFrames)> {
        self.sites.get(view.checked_sub(1)? as usize)
    }
    /// Authored plan backing this snapshot.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Whether the viewport preference is dark mode.
    pub fn viewport_dark(&self) -> bool {
        self.viewport_dark
    }

    /// Underlying layout-free [`StyleTree`] for SSR/development/test inspection.
    pub fn tree(&self) -> &StyleTree {
        &self.tree
    }

    /// Mutable access to the snapshot's [`StyleTree`].
    pub fn tree_mut(&mut self) -> &mut StyleTree {
        &mut self.tree
    }

    /// Root view ids of this snapshot in document order.
    pub fn roots(&self) -> Vec<SsrViewId> {
        self.tree.roots()
    }

    /// Borrow a snapshot node by its [`SsrViewId`].
    pub fn view_node(&self, view: SsrViewId) -> Option<SsrNode<'_>> {
        self.tree.node(view)
    }

    /// Chosen option of a `<select>` node, if any.
    pub fn select_chosen(&self, view: SsrViewId) -> Option<exact_kernel_style::Choice> {
        self.tree.select_chosen(view)
    }

    /// Snapshot `SsrViewId`s whose `testId` equals `test_id`.
    pub fn find_views_by_test_id(&self, test_id: &str) -> Vec<SsrViewId> {
        self.tree.find_by_test_id(test_id)
    }

    fn head_node(&self, id: ViewId) -> Option<exact_plan_kernel_helpers::head::HeadNode<'_>> {
        let node = self.tree.node(id)?;
        let kids = node.children();
        Some((
            node.node_type,
            node.props,
            exact_plan_kernel_helpers::head::Children::owned(kids),
        ))
    }

    /// Active document `<head>` fields (skipping inactive navigation routes).
    pub fn head(&self) -> exact_plan_kernel_helpers::head::Head {
        exact_plan_kernel_helpers::head::head_of(self.tree.roots(), |id| self.head_node(id))
    }

    /// Visible views in reverse sibling order. A retained subtree bypasses route selection.
    pub fn visible_views(
        &self,
        retain: impl Fn(ViewId, &exact_kernel_style::PropList) -> bool,
    ) -> Vec<ViewId> {
        let mut pending: Vec<_> = self.roots().into_iter().map(|id| (id, false)).collect();
        let mut hidden = std::collections::HashSet::new();
        let mut views = Vec::new();
        while let Some((id, retained)) = pending.pop() {
            let node = self.head_node(id).expect("mounted view");
            let retained = retained || retain(id, node.1);
            if !retained {
                if hidden.contains(&id) {
                    continue;
                }
                hidden.extend(exact_plan_kernel_helpers::head::unselected(
                    &|id| self.head_node(id),
                    &node,
                ));
            }
            pending.extend(node.2.iter().map(|id| (id, retained)));
            views.push(id);
        }
        views
    }

    /// Whether `view` lies under a route unselected by its navigation root.
    pub fn inactive(&self, view: ViewId) -> bool {
        exact_plan_kernel_helpers::head::inactive_of(
            view,
            |id| self.head_node(id),
            |id| self.tree.node(id).and_then(|n| n.parent),
            |_| None,
        )
    }

    /// Authored plan `NodesId` for a snapshot `ViewId`.
    pub fn view_site(&self, view: ViewId) -> Option<NodesId> {
        self.site_entry(view).map(|(site, _)| *site)
    }

    /// Authored plan `NodesId` and lexical [`SsrInstanceStep`] path for a snapshot `ViewId`.
    pub fn view_site_path(&self, view: ViewId) -> Option<(NodesId, Vec<SsrInstanceStep>)> {
        self.site_entry(view)
            .map(|(site, frames)| (*site, frames_to_steps(frames)))
    }

    /// Every mounted `(ViewId, NodesId, Vec<SsrInstanceStep>)` in kernel-view order.
    pub fn view_sites_all(&self) -> Vec<(ViewId, NodesId, Vec<SsrInstanceStep>)> {
        self.sites
            .iter()
            .enumerate()
            .map(|(idx, (site, frames))| ((idx + 1) as ViewId, *site, frames_to_steps(frames)))
            .collect()
    }

    /// Virtualized `List` snapshot for a mounted `List` `ViewId`, if any.
    pub fn collection(&self, view: ViewId) -> Option<&SsrCollection> {
        self.collections.get(&view)
    }

    /// Map a `CoreEngine` `Node` to its snapshot [`SsrNode`].
    pub fn node(&self, node: Node) -> Option<SsrNode<'_>> {
        self.tree.node(self.mapping.to_view(node)?)
    }

    /// Map a snapshot `ViewId` (e.g. returned by `NodeRef::source_of`) back to `CoreEngine` `Node`.
    pub fn map_back(&self, view: ViewId) -> Node {
        self.mapping.to_core(view).unwrap_or(view)
    }

    /// Authored plan `NodesId` for a mounted `CoreEngine` node.
    pub fn site_of(&self, node: Node) -> Option<NodesId> {
        self.view_site(self.mapping.to_view(node)?)
    }

    /// Every mounted `(CoreEngine Node, authored NodesId)` pair in the snapshot.
    pub fn sites_all(&self) -> Vec<(Node, NodesId)> {
        match &self.mapping {
            NodeMapping::Identity(_) => self
                .sites
                .iter()
                .enumerate()
                .map(|(i, &(s, _))| ((i + 1) as Node, s))
                .collect(),
            NodeMapping::Mapped(c2k, _) => c2k
                .iter()
                .filter_map(|(&c, &v)| Some((c, self.site_entry(v)?.0)))
                .collect(),
        }
    }

    /// Resolved token names and authored text for `(node, row)`, if a token was read.
    pub fn row_token(&self, node: Node, row: StyleId) -> Option<(Vec<String>, String)> {
        self.view_row_token(self.mapping.to_view(node)?, row)
    }

    /// Resolved token names and authored text for a snapshot `ViewId`.
    pub fn view_row_token(&self, view: ViewId, row: StyleId) -> Option<(Vec<String>, String)> {
        self.tokens.get(&(view, row)).map(|t| (**t).clone())
    }

    /// Every `(property_name, token_text)` pair written on `node` via a design token.
    pub fn node_tokens(&self, node: Node) -> Vec<(String, String)> {
        let Some(view) = self.mapping.to_view(node) else {
            return Vec::new();
        };
        let mut out: Vec<(String, String)> = self
            .tokens
            .iter()
            .filter(|((v, _), _)| *v == view)
            .map(|((_, row), tok)| (row.name().to_owned(), tok.1.clone()))
            .collect();
        out.sort();
        out
    }

    /// Effective mode tuple index at `node`.
    pub fn tuple_at(&self, node: Node) -> u32 {
        self.mapping
            .to_view(node)
            .and_then(|view| self.tuples.get(&view).copied())
            .unwrap_or(0)
    }

    /// Effective mode tuple index at snapshot `ViewId`.
    pub fn view_tuple_at(&self, view: ViewId) -> u32 {
        self.tuples.get(&view).copied().unwrap_or(0)
    }

    /// Window-level `(axis_name, value_name)` mode assignments.
    pub fn modes(&self) -> Vec<(String, String)> {
        decode_tuple_modes(&self.plan, 0)
    }

    /// Effective `(axis_name, value_name)` mode assignments at `node`.
    pub fn modes_of_view(&self, node: Node) -> Option<Vec<(String, String)>> {
        Some(decode_tuple_modes(&self.plan, self.tuple_at(node)))
    }

    /// Active `(RegionsId, arm_index, Option<ComponentUsesId>)` regions in this snapshot.
    pub fn active_regions(&self) -> &BTreeSet<(RegionsId, usize, Option<ComponentUsesId>)> {
        &self.active_regions
    }

    /// Committed session entries followed by traps from evaluating snapshot bindings.
    pub fn journal(&self) -> impl Iterator<Item = &str> {
        self.journal.iter().map(String::as_str)
    }

    /// Root slot value by authored name.
    pub fn slot(&self, name: &str) -> Option<&Value> {
        let idx = self
            .plan
            .slots
            .iter()
            .position(|s| s.owner.is_none() && self.plan.str(s.name) == name)?;
        self.eval.slots.get(idx)
    }

    /// Root derive value by authored name.
    pub fn derive(&self, name: &str) -> Option<Value> {
        let idx = self
            .plan
            .derives
            .iter()
            .position(|d| d.owner.is_none() && self.plan.str(d.name) == name)?;
        if let Some(Some(v)) = self.eval.cached_derives.borrow().get(idx) {
            return Some(v.clone());
        }
        let body = self.plan.derives[idx].body;
        self.eval.eval_in(&self.plan, body, &[]).ok()
    }

    fn resource_idx(&self, name: &str) -> Option<usize> {
        self.plan
            .resources
            .iter()
            .position(|r| self.plan.str(r.name) == name)
    }

    /// Resource value by authored name.
    pub fn resource(&self, name: &str) -> Option<&Value> {
        self.eval.resource(self.resource_idx(name)?)
    }

    /// Whether a named resource currently holds a placeholder rather than a settled answer.
    pub fn resource_is_placeholder(&self, name: &str) -> bool {
        self.resource_idx(name)
            .and_then(|idx| self.eval.resource_is_placeholder.get(idx).copied())
            .unwrap_or(false)
    }

    fn route(&self) -> Option<(&Routes, exact_route::Router)> {
        let routes = self.eval.routes.as_deref()?;
        let value = self.eval.slots.get(self.plan.router?.0 as usize)?;
        Some((routes, routes.router(value)?))
    }

    /// The positional `Entry` value from this snapshot's router top.
    pub fn route_top_value(&self) -> Option<Value> {
        let (routes, router) = self.route()?;
        Some(routes.entry_value(exact_route::top(&router)?))
    }

    /// Whether `location` matches a declared non-notfound route pattern.
    pub fn route_matches(&self, location: &str) -> bool {
        self.eval
            .routes
            .as_deref()
            .is_some_and(|r| r.table.matches_pattern(location).is_some())
    }

    /// Canonical location of a retained visit by id (without fragment).
    pub fn visit_location(&self, id: u64) -> Option<String> {
        let (_, router) = self.route()?;
        router
            .tabs
            .iter()
            .flat_map(|tab| &tab.stack)
            .find(|entry| entry.id == id)
            .map(|entry| entry.url.clone())
    }

    /// Location of the visit beneath visit `id` on the stack that holds it.
    pub fn location_beneath(&self, id: u64) -> Option<String> {
        let (_, router) = self.route()?;
        router.tabs.iter().find_map(|tab| {
            let at = tab.stack.iter().position(|e| e.id == id)?;
            at.checked_sub(1).map(|below| tab.stack[below].url.clone())
        })
    }

    /// Evaluate `code` at the root of this snapshot.
    pub fn eval_root(&self, code: Code) -> Result<Value, String> {
        self.eval.eval_in(&self.plan, code, &[])
    }

    /// Evaluate `code` at the root and return both its value and tracked reads.
    pub fn eval_root_tracking(&self, code: Code) -> Result<SsrEvalOutcome, String> {
        let mut reads = Vec::new();
        let value = self
            .eval
            .eval_program(&self.plan, code, &[], Some(&mut reads))?;
        Ok(SsrEvalOutcome { value, reads })
    }

    /// Evaluate `program.code(code)` in `node`'s committed lexical frame using `exact-core-eval`.
    pub fn eval_at(&self, node: Node, program: &Plan, code: Code) -> Result<Value, String> {
        let view = self
            .mapping
            .to_view(node)
            .ok_or_else(|| format!("no node {node} is mounted"))?;
        self.eval
            .eval_in(program, code, self.site_entry(view).map_or(&[], |(_, f)| f))
    }

    /// Evaluate code in the view's committed lexical frame.
    pub fn eval_at_view(&self, view: ViewId, code: Code) -> Result<Value, String> {
        self.eval.eval_in(
            &self.plan,
            code,
            self.site_entry(view).map_or(&[], |(_, f)| f),
        )
    }

    /// First mounted node with the given test ID.
    pub fn find_by_test_id(&self, test_id: &str) -> Option<Node> {
        self.tree
            .find_by_test_id(test_id)
            .into_iter()
            .find_map(|id| self.mapping.to_core(id))
    }

    /// Events handled at the view's declaration.
    pub fn handlers_of_view(&self, view: ViewId) -> Vec<exact_plan::EventKind> {
        self.site_entry(view).map_or_else(Vec::new, |(site, _)| {
            self.plan
                .node(*site)
                .handlers
                .iter()
                .map(|h| self.plan.handler(h).event)
                .collect()
        })
    }
}

fn decode_tuple_modes(plan: &Plan, mut tuple: u32) -> Vec<(String, String)> {
    let mut out: Vec<_> = plan
        .axes
        .iter()
        .rev()
        .map(|axis| {
            let vals: Vec<&str> = plan.str(axis.values).split('|').collect();
            let count = (vals.len() as u32).max(1);
            let idx = (tuple % count) as usize;
            tuple /= count;
            (
                plan.str(axis.name).to_owned(),
                vals.get(idx).copied().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    out.reverse();
    out
}

fn build_snapshot(
    plan: Arc<Plan>,
    index: &PlanIndex,
    eval: EvalState,
    journal: &[String],
    root_font: Option<f32>,
) -> Result<DevStyleSnapshot, String> {
    let mut builder = Builder::new(&plan, index, &eval);
    builder.journal.extend_from_slice(journal);
    builder.build_roots();
    let mut tree = StyleTree::new();
    if let Some(pt) = root_font {
        tree.set_root_font_size(pt)?;
    }
    if !builder.ops.is_empty() {
        tree.apply(&builder.ops)
            .map_err(|e| format!("style snapshot apply failed: {e}"))?;
    }
    let Builder {
        sites,
        tokens,
        tuples,
        collections,
        active_regions,
        journal,
        ..
    } = builder;
    let max_view = sites.len() as u32;
    Ok(DevStyleSnapshot {
        plan,
        tree,
        mapping: NodeMapping::Identity(max_view),
        sites,
        tokens,
        tuples,
        collections,
        active_regions,
        viewport_dark: false,
        journal,
        eval,
    })
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Build a runner-free [`DevStyleSnapshot`] synced to this engine's committed state.
    pub fn style_snapshot(&self) -> Result<DevStyleSnapshot, String> {
        let session = self
            .session
            .as_ref()
            .ok_or("open a URL before reading development facts")?;
        let authored_arc = Arc::clone(&self.plan);
        let authored: &Plan = &authored_arc;

        let routes = authored
            .router
            .is_some()
            .then(|| Routes::for_window(authored, self.window.rooted).map(Rc::new))
            .transpose()?;
        let index = Rc::new(PlanIndex::new(Arc::clone(&authored_arc)));
        let mut eval = EvalState::new(&index, routes, session.now());
        for (i, slot) in eval.slots.iter_mut().enumerate() {
            *slot = session.slot(SlotsId(i as u32)).cloned().unwrap_or_default();
        }
        for i in 0..authored.resources.len() {
            let Some((pending, placeholder, current, value, failure)) =
                session.resource_snapshot_at(i)
            else {
                eval.load_static_resources(false);
                break;
            };
            eval.resources[i] = value.map(|v| OnceCell::from(Some(v))).unwrap_or_default();
            eval.resource_is_placeholder[i] = placeholder;
            eval.pending_resources[i] = pending;
            eval.current_resources[i] = current;
            eval.failed_resources[i] = failure;
        }
        for (i, m) in authored.mutations.iter().enumerate() {
            if let Some((pending, failure)) = session.mutation_snapshot(authored.str(m.name)) {
                eval.pending_mutations[i] = pending;
                eval.mutation_failures[i] = failure;
            }
        }
        for row in &authored.resource_pages {
            let name = authored.str(authored.resource(row.resource).name);
            if let Some(t) = session.resource_tail(name) {
                eval.tail.insert(row.resource.0 as usize, t);
            }
        }
        // Initialize owned (scoped/arm) slots from their plan initializers so expressions
        // inside mounted regions/component uses evaluate against real values.
        eval.init_slots(|_, s| s.owner.is_some());

        let mut snap = build_snapshot(
            authored_arc,
            &index,
            eval,
            session.journal(),
            Some(session.core().body_font().points()),
        )?;
        let view_count = snap.sites.len();

        let empty_keys: Rc<[String]> = Rc::from([]);
        let to_rc = |v: Vec<String>| {
            (!v.is_empty())
                .then(|| Rc::from(v))
                .unwrap_or_else(|| Rc::clone(&empty_keys))
        };
        // `(cursor, first, overflow)`: zero heap allocs for unique `(site, keys)` entries.
        let mut snap_entries: HashMap<(u32, Rc<[String]>), (usize, ViewId, Vec<ViewId>)> =
            HashMap::with_capacity(view_count);
        let mut last_frames: Option<(usize, Rc<[String]>)> = None;
        for (idx, (site, frames)) in snap.sites.iter().enumerate() {
            let view = (idx + 1) as ViewId;
            let ptr = Rc::as_ptr(frames) as *const () as usize;
            let keys = if frames.is_empty() {
                Rc::clone(&empty_keys)
            } else if let Some((_, k)) = last_frames.as_ref().filter(|(p, _)| *p == ptr) {
                Rc::clone(k)
            } else {
                let row_key = |f: &Rc<DevFrame>| match &f.kind {
                    FrameKind::Row { key, .. } => Some(key.clone()),
                    _ => None,
                };
                let rc = to_rc(frames.iter().filter_map(row_key).collect());
                last_frames = Some((ptr, Rc::clone(&rc)));
                rc
            };
            snap_entries
                .entry((site.0, keys))
                .and_modify(|(_, _, rest)| rest.push(view))
                .or_insert((0, view, Vec::new()));
        }

        let (core, reader) = (session.core(), session.reader());
        let mut core_to_kernel = HashMap::with_capacity(view_count);
        let mut kernel_to_core = vec![None; view_count];
        let mut live_overrides = Vec::new();
        let mut last_addr: Option<(String, Rc<[String]>)> = None;
        let mut stack: Vec<_> = self.view.sites.roots.iter().rev().copied().collect();
        while let Some(slot_id) = stack.pop() {
            let pair = self
                .view
                .sites
                .site(core, slot_id)
                .filter(|(_, s)| s.declaration != exact_core_plan::lists::VIEW)
                .and_then(|(_, s)| {
                    let c = self
                        .view
                        .numbers
                        .held(slot_id)
                        .or_else(|| reader.number(slot_id))?;
                    Some((s.declaration, c))
                });
            if let Some((decl, c)) = pair {
                let keys = with_row_address(core, slot_id, |addr| {
                    if let Some((_, k)) = last_addr.as_ref().filter(|(p, _)| p == addr) {
                        return Rc::clone(k);
                    }
                    let rc = to_rc(parse_core_row_keys(addr).unwrap_or_default());
                    last_addr = Some((addr.to_owned(), Rc::clone(&rc)));
                    rc
                })
                .unwrap_or_else(|| Rc::clone(&empty_keys));
                let popped = snap_entries
                    .get_mut(&(decl, keys))
                    .and_then(|(cur, first, rest)| {
                        let out = if *cur == 0 {
                            *first
                        } else {
                            *rest.get(*cur - 1)?
                        };
                        *cur += 1;
                        Some(out)
                    });
                if let Some(r) = popped {
                    core_to_kernel.insert(c, r);
                    if let Some(slot) = kernel_to_core.get_mut(r.wrapping_sub(1) as usize) {
                        *slot = Some(c);
                    }
                    if let Some(row) = reader.get(slot_id) {
                        use exact_core::scene_delta::{columns::Value as Column, StringProperty};
                        use exact_kernel_style::{PropId, PropValue};
                        let props = snap.tree.node(r).unwrap().props;
                        let mut set = |prop, value: Option<PropValue>| {
                            if props.get(prop) != value.as_ref() {
                                live_overrides.push(match value {
                                    Some(value) => Op::SetProp { id: r, prop, value },
                                    None => Op::ClearProp { id: r, prop },
                                });
                            }
                        };
                        if let Some(v) = row.properties.string(StringProperty::Value) {
                            v.with_str(|t| set(PropId::Value, Some(t.into())));
                        }
                        if props.contains(PropId::Start) || props.contains(PropId::End) {
                            let cols = row.properties.carried();
                            for prop in [PropId::Start, PropId::End, PropId::Max] {
                                let val = match cols.as_ref().and_then(|c| c.get(prop as u16)) {
                                    Some(Column::Float(b)) => Some(f64::from_bits(*b).into()),
                                    Some(Column::Str(t)) => Some(t.with_str(|s| s.into())),
                                    _ => None,
                                };
                                set(prop, val);
                            }
                        }
                        if let Some(res) = session.text_reservation(slot_id) {
                            set(PropId::TextReservation, Some(res.into()));
                        }
                        row.text.with_str(|text| {
                            if !text.is_empty() && props.str(PropId::Text) != Some(text) {
                                set(PropId::Text, Some(text.into()));
                            }
                        });
                    }
                }
            }
            let order = reader.child_order(slot_id);
            stack.extend((0..order.len()).rev().filter_map(|i| order.get(i)));
        }
        if !live_overrides.is_empty() {
            snap.tree.apply(&live_overrides)?;
        }
        snap.mapping = NodeMapping::Mapped(core_to_kernel, kernel_to_core);
        Ok(snap)
    }
}

/// Project a static [`Plan`] at `url` (reusing a cached [`Routes`] when supplied) with optional
/// root slot overrides into a [`DevStyleSnapshot`] without booting `CoreEngine`.
pub fn project_static_snapshot_at(
    plan: &Plan,
    url: &str,
    cached_routes: Option<Rc<Routes>>,
    slot_overrides: &[(&str, Value)],
) -> Result<DevStyleSnapshot, String> {
    let index = Rc::new(PlanIndex::new(Arc::new(plan.clone())));
    project_static_snapshot_indexed(&index, url, cached_routes, slot_overrides)
}

/// Project a static [`Plan`] at `url` reusing a shared [`PlanIndex`] across route boots
/// (zero repeated plan clones, zero O(N^2) child scans, shared step/lookup cache) (`LLP 1243.001` D3).
pub fn project_static_snapshot_indexed(
    index: &Rc<PlanIndex>,
    url: &str,
    cached_routes: Option<Rc<Routes>>,
    slot_overrides: &[(&str, Value)],
) -> Result<DevStyleSnapshot, String> {
    let plan = &index.plan;
    let routes = cached_routes
        .map(Ok)
        .or_else(|| plan.router.map(|_| Routes::new(plan).map(Rc::new)))
        .transpose()?;
    let mut eval = EvalState::new(index, routes, 0.0);
    if !plan.resources.is_empty() {
        eval.load_static_resources(true);
    }
    if let (Some(router_slot), Some(r)) = (plan.router, eval.routes.as_deref()) {
        let initial = r.launch(url).or_else(|_| r.launch("/"))?;
        eval.slots[router_slot.0 as usize] = initial;
    }
    eval.init_slots(|i, _| Some(SlotsId(i as u32)) != plan.router);
    for &(name, ref val) in slot_overrides {
        for (i, s) in plan.slots.iter().enumerate() {
            if s.owner.is_none() && plan.str(s.name) == name {
                eval.slots[i] = val.clone();
            }
        }
    }
    build_snapshot(Arc::clone(plan), index, eval, &[], None)
}

/// Project a static [`Plan`] (at its initial state, or with explicit root slot overrides) into a
/// [`DevStyleSnapshot`] without booting `CoreEngine`.
pub fn project_static_snapshot(
    plan: &Plan,
    slot_overrides: &[(&str, Value)],
) -> Result<DevStyleSnapshot, String> {
    project_static_snapshot_at(plan, "/", None, slot_overrides)
}
