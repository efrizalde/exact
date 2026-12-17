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
use super::*;
use builder::Builder;
use exact_core_eval::{run, ResourcePart, Scope, Step, Trap};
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
use helpers::{static_resources, viewport_record};
pub use index::PlanIndex;
use std::cell::RefCell;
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
pub(crate) enum DevFrame {
    When {
        region: u32,
        arm: usize,
        slots: HashMap<u32, Value>,
    },
    Row {
        region: u32,
        item: Value,
        index: usize,
        key: String,
        key_value: Value,
        slots: HashMap<u32, Value>,
    },
    Bound {
        region: u32,
        arm: usize,
        value: Value,
        slots: HashMap<u32, Value>,
    },
    ComponentUse {
        carrier_region: u32,
        args: HashMap<u32, Code>,
        values: HashMap<u32, Value>,
        slots: HashMap<u32, Value>,
    },
}

impl DevFrame {
    pub(super) fn slots(&self) -> &HashMap<u32, Value> {
        match self {
            Self::When { slots, .. }
            | Self::Row { slots, .. }
            | Self::Bound { slots, .. }
            | Self::ComponentUse { slots, .. } => slots,
        }
    }

    pub(super) fn slots_mut(&mut self) -> &mut HashMap<u32, Value> {
        match self {
            Self::When { slots, .. }
            | Self::Row { slots, .. }
            | Self::Bound { slots, .. }
            | Self::ComponentUse { slots, .. } => slots,
        }
    }
}

/// Snapshot of committed session values used by [`DevScope`] during projection and `eval_at`.
pub(super) struct EvalState {
    pub(super) slots: Vec<Value>,
    pub(super) resources: Vec<Option<Value>>,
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
}

impl EvalState {
    pub(super) fn eval_in(
        &self,
        plan: &Plan,
        code: Code,
        frames: &[Rc<DevFrame>],
    ) -> Result<Value, String> {
        let same_plan = std::ptr::eq(plan, self.index.plan.as_ref());
        if let Some(value) = self.eval_lookup(plan, code, frames) {
            return Ok(value);
        }
        let steps: Rc<[Step]> = if same_plan {
            self.index.steps(code)?
        } else {
            exact_core_eval::lower(plan.code(code))?.into()
        };
        let mut extra_derives = HashMap::new();
        let mut scope = DevScope {
            plan,
            state: self,
            frames,
            extra_derives: &mut extra_derives,
            tracked_reads: None,
        };
        run(&steps, plan, &mut scope).map_err(|e| format!("{e:?}"))
    }

    fn eval_lookup(&self, plan: &Plan, code: Code, frames: &[Rc<DevFrame>]) -> Option<Value> {
        if !std::ptr::eq(plan, self.index.plan.as_ref()) {
            return None;
        }
        let query = self.index.lookups.get(&(code.offset, code.len))?;
        let mut extra_derives = HashMap::new();
        let mut scope = DevScope {
            plan,
            state: self,
            frames,
            extra_derives: &mut extra_derives,
            tracked_reads: None,
        };
        if scope.component_arg_val(query.list_derive_id).is_some() {
            return None;
        }
        let key_val = run(&query.key_steps, plan, &mut scope).ok()?;
        let key = key_val.as_str()?;
        let list_val = scope.derive(query.list_derive_id, 0).ok()?;
        self.index.lookup(query, &list_val, key)
    }

    fn eval_tracking_in(
        &self,
        plan: &Plan,
        code: Code,
        frames: &[Rc<DevFrame>],
    ) -> Result<SsrEvalOutcome, String> {
        let steps: Rc<[Step]> = if std::ptr::eq(plan, self.index.plan.as_ref()) {
            self.index.steps(code)?
        } else {
            exact_core_eval::lower(plan.code(code))?.into()
        };
        let mut tracked = Vec::new();
        let mut extra_derives = HashMap::new();
        let mut scope = DevScope {
            plan,
            state: self,
            frames,
            extra_derives: &mut extra_derives,
            tracked_reads: Some(&mut tracked),
        };
        let value = run(&steps, plan, &mut scope).map_err(|e| format!("{e:?}"))?;
        Ok(SsrEvalOutcome {
            value,
            reads: tracked,
        })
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

    fn row_or_bound_frames(&self) -> impl Iterator<Item = &DevFrame> {
        self.frames().filter(|f| {
            matches!(
                f,
                DevFrame::Row { .. } | DevFrame::Bound { .. } | DevFrame::When { .. }
            )
        })
    }

    fn component_arg(&self, derive_id: u32) -> Option<&exact_plan::Code> {
        self.frames().find_map(|frame| match frame {
            DevFrame::ComponentUse { args, .. } => args.get(&derive_id),
            _ => None,
        })
    }

    fn component_arg_val(&self, derive_id: u32) -> Option<&Value> {
        self.frames().find_map(|frame| match frame {
            DevFrame::ComponentUse { values, .. } => values.get(&derive_id),
            _ => None,
        })
    }
    fn frame_slot_val(&self, slot_id: u32) -> Option<&Value> {
        self.frames().find_map(|f| f.slots().get(&slot_id))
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
        let cacheable_const = same_plan
            && self
                .state
                .index
                .is_const_derive
                .get(idx)
                .copied()
                .unwrap_or(false);
        if cacheable_const {
            if let Some(Some(v)) = self.state.index.const_derives.borrow().get(idx) {
                return Ok(v.clone());
            }
        }
        let cacheable_root = same_plan && d_row.owner.is_none();
        if cacheable_root {
            if let Some(Some(v)) = self.state.cached_derives.borrow().get(idx) {
                return Ok(v.clone());
            }
        }
        let value = if let Some(found) = self.state.eval_lookup(self.plan, d_row.body, self.frames)
        {
            found
        } else {
            let indexed = self.state.index.derives.get(idx).filter(|_| same_plan);
            let steps = if let Some(Some(s)) = indexed {
                s.clone()
            } else if let Some(s) = self.extra_derives.get(&index) {
                s.clone()
            } else {
                let lowered: Rc<[Step]> = exact_core_eval::lower(self.plan.code(d_row.body))
                    .map_err(|_| Trap::Malformed { pc })?
                    .into();
                self.extra_derives.insert(index, lowered.clone());
                lowered
            };
            // Evaluate derive without polluting outer tracked_reads with internal derive loads,
            // matching `vm::Demand` where `LoadDerive` records only the top-level derive index.
            let mut inner = DevScope {
                plan: self.plan,
                state: self.state,
                frames: self.frames,
                extra_derives: self.extra_derives,
                tracked_reads: None,
            };
            run(&steps, self.plan, &mut inner)?
        };
        if cacheable_const {
            if let Some(slot) = self.state.index.const_derives.borrow_mut().get_mut(idx) {
                *slot = Some(value.clone());
            }
        } else if cacheable_root {
            if let Some(slot) = self.state.cached_derives.borrow_mut().get_mut(idx) {
                *slot = Some(value.clone());
            }
        }
        Ok(value)
    }

    fn resource(&mut self, index: u32, part: ResourcePart, _pc: usize) -> Result<Value, Trap> {
        if let Some(reads) = &mut self.tracked_reads {
            let op = match part {
                ResourcePart::Value => Opcode::LoadResource,
                ResourcePart::Pending => Opcode::PendingResource,
                ResourcePart::Failed => Opcode::FailedResource,
                ResourcePart::Current => Opcode::CurrentResource,
                ResourcePart::HasMore => Opcode::HasMoreResource,
                ResourcePart::Capped => Opcode::CappedResource,
                ResourcePart::PendingMore => Opcode::PendingMoreResource,
                ResourcePart::FailedMore => Opcode::FailedMoreResource,
                ResourcePart::FailureMore => Opcode::FailureMoreResource,
            };
            reads.push((op, u64::from(index)));
        }
        let i = index as usize;
        match part {
            ResourcePart::HasMore
            | ResourcePart::Capped
            | ResourcePart::PendingMore
            | ResourcePart::FailedMore
            | ResourcePart::FailureMore => {
                let cell = part as usize - ResourcePart::HasMore as usize;
                Ok(self
                    .state
                    .tail
                    .get(&i)
                    .map(|flags| flags[cell].clone())
                    .unwrap_or_else(|| {
                        if matches!(part, ResourcePart::FailureMore) {
                            Value::NONE
                        } else {
                            Value::Bool(false)
                        }
                    }))
            }
            ResourcePart::Value => Ok(self
                .state
                .resources
                .get(i)
                .and_then(|v| v.clone())
                .unwrap_or(Value::Unit)),
            ResourcePart::Current => Ok(Value::Bool(
                self.state
                    .current_resources
                    .get(i)
                    .copied()
                    .unwrap_or(false),
            )),
            ResourcePart::Pending => Ok(Value::Bool(
                self.state
                    .pending_resources
                    .get(i)
                    .copied()
                    .unwrap_or(false),
            )),
            ResourcePart::Failed => Ok(Value::Bool(
                self.state
                    .failed_resources
                    .get(i)
                    .is_some_and(Option::is_some),
            )),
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
        if failed {
            Ok(Value::Bool(
                self.state
                    .mutation_failures
                    .get(index)
                    .is_some_and(|v| !matches!(v, Value::Option(None))),
            ))
        } else {
            Ok(Value::Bool(
                self.state
                    .pending_mutations
                    .get(index)
                    .copied()
                    .unwrap_or(false),
            ))
        }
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
        if let Some(code) = self.component_arg(id) {
            if let Ok(steps) = self.state.index.steps(*code) {
                return Some(steps);
            }
        }
        if let Some(Some(s)) = self.state.index.derives.get(id as usize) {
            return Some(s.clone());
        }
        self.plan
            .derives
            .get(id as usize)
            .and_then(|row| self.state.index.steps(row.body).ok())
    }

    fn cut(&self, region: Option<u32>) -> Option<u16> {
        let mut depth = 0u16;
        for f in self.frames() {
            match f {
                DevFrame::ComponentUse { carrier_region, .. } => {
                    if region == Some(*carrier_region) {
                        return Some(depth);
                    }
                }
                DevFrame::When { region: r, .. }
                | DevFrame::Row { region: r, .. }
                | DevFrame::Bound { region: r, .. } => {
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
        self.row_or_bound_frames()
            .nth(depth as usize)
            .and_then(|f| match f {
                DevFrame::Row { item, .. } => Some(item.clone()),
                _ => None,
            })
            .ok_or(Trap::BadScope { pc, depth })
    }

    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.row_or_bound_frames()
            .nth(depth as usize)
            .and_then(|f| match f {
                DevFrame::Row { index, .. } => Some(Value::Number(*index as f64)),
                _ => None,
            })
            .ok_or(Trap::BadScope { pc, depth })
    }

    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.row_or_bound_frames()
            .nth(depth as usize)
            .and_then(|f| match f {
                DevFrame::Bound { value, .. } => Some(value.clone()),
                _ => None,
            })
            .ok_or(Trap::BadScope { pc, depth })
    }
}

/// Snapshot node id (matches the wire view id within [`DevStyleSnapshot`]).
pub type SsrViewId = ViewId;

/// Borrowed read-only node handle inside a [`DevStyleSnapshot`].
pub type SsrNode<'a> = StyleNodeRef<'a>;

/// Read-only development & SSR inspection snapshot over a live [`CoreEngine`] session or static [`Plan`].
pub struct DevStyleSnapshot {
    plan: Arc<Plan>,
    tree: StyleTree,
    core_to_kernel: HashMap<Node, ViewId>,
    kernel_to_core: HashMap<ViewId, Node>,
    sites: HashMap<ViewId, (NodesId, Vec<Rc<DevFrame>>)>,
    tokens: HashMap<(ViewId, StyleId), (Vec<String>, String)>,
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
        .filter_map(|f| match f.as_ref() {
            DevFrame::When { region, arm, .. } => Some(SsrInstanceStep::Arm {
                region: RegionsId(*region),
                arm: Some(*arm),
            }),
            DevFrame::Bound { region, arm, .. } => Some(SsrInstanceStep::Arm {
                region: RegionsId(*region),
                arm: Some(*arm),
            }),
            DevFrame::Row {
                region, key_value, ..
            } => Some(SsrInstanceStep::Row {
                region: RegionsId(*region),
                key: key_value.clone(),
            }),
            DevFrame::ComponentUse { .. } => None,
        })
        .collect()
}

impl DevStyleSnapshot {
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
        self.sites.get(&view).map(|(site, _)| *site)
    }

    /// Authored plan `NodesId` and lexical [`SsrInstanceStep`] path for a snapshot `ViewId`.
    pub fn view_site_path(&self, view: ViewId) -> Option<(NodesId, Vec<SsrInstanceStep>)> {
        self.sites
            .get(&view)
            .map(|(site, frames)| (*site, frames_to_steps(frames)))
    }

    /// Every mounted `(ViewId, NodesId, Vec<SsrInstanceStep>)` in kernel-view order.
    pub fn view_sites_all(&self) -> Vec<(ViewId, NodesId, Vec<SsrInstanceStep>)> {
        let mut out: Vec<_> = self
            .sites
            .iter()
            .map(|(&view, (site, frames))| (view, *site, frames_to_steps(frames)))
            .collect();
        out.sort_by_key(|(view, _, _)| *view);
        out
    }

    /// Virtualized `List` snapshot for a mounted `List` `ViewId`, if any.
    pub fn collection(&self, view: ViewId) -> Option<&SsrCollection> {
        self.collections.get(&view)
    }

    /// Map a `CoreEngine` `Node` to its snapshot [`SsrNode`].
    pub fn node(&self, node: Node) -> Option<SsrNode<'_>> {
        let view = *self.core_to_kernel.get(&node)?;
        self.tree.node(view)
    }

    /// Map a snapshot `ViewId` (e.g. returned by `NodeRef::source_of`) back to `CoreEngine` `Node`.
    pub fn map_back(&self, view: ViewId) -> Node {
        self.kernel_to_core.get(&view).copied().unwrap_or(view)
    }

    /// Authored plan `NodesId` for a mounted `CoreEngine` node.
    pub fn site_of(&self, node: Node) -> Option<NodesId> {
        let view = *self.core_to_kernel.get(&node)?;
        self.sites.get(&view).map(|(site, _)| *site)
    }

    /// Every mounted `(CoreEngine Node, authored NodesId)` pair in the snapshot.
    pub fn sites_all(&self) -> Vec<(Node, NodesId)> {
        self.core_to_kernel
            .iter()
            .filter_map(|(&core_node, &view)| {
                self.sites.get(&view).map(|(site, _)| (core_node, *site))
            })
            .collect()
    }

    /// Resolved token names and authored text for `(node, row)`, if a token was read.
    pub fn row_token(&self, node: Node, row: StyleId) -> Option<(Vec<String>, String)> {
        let view = *self.core_to_kernel.get(&node)?;
        self.tokens.get(&(view, row)).cloned()
    }

    /// Resolved token names and authored text for a snapshot `ViewId`.
    pub fn view_row_token(&self, view: ViewId, row: StyleId) -> Option<(Vec<String>, String)> {
        self.tokens.get(&(view, row)).cloned()
    }

    /// Every `(property_name, token_text)` pair written on `node` via a design token.
    pub fn node_tokens(&self, node: Node) -> Vec<(String, String)> {
        let Some(&view) = self.core_to_kernel.get(&node) else {
            return Vec::new();
        };
        let mut out: Vec<(String, String)> = self
            .tokens
            .iter()
            .filter(|((v, _), _)| *v == view)
            .map(|((_, row), (_, text))| (row.name().to_owned(), text.clone()))
            .collect();
        out.sort();
        out
    }

    /// Effective mode tuple index at `node`.
    pub fn tuple_at(&self, node: Node) -> u32 {
        self.core_to_kernel
            .get(&node)
            .and_then(|view| self.tuples.get(view).copied())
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
        let tuple = self.tuple_at(node);
        Some(decode_tuple_modes(&self.plan, tuple))
    }

    /// Active `(RegionsId, arm_index, Option<ComponentUsesId>)` regions in this snapshot.
    pub fn active_regions(&self) -> &BTreeSet<(RegionsId, usize, Option<ComponentUsesId>)> {
        &self.active_regions
    }

    /// Binding evaluation traps recorded while building this snapshot.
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

    /// Resource value by authored name.
    pub fn resource(&self, name: &str) -> Option<&Value> {
        let idx = self
            .plan
            .resources
            .iter()
            .position(|r| self.plan.str(r.name) == name)?;
        self.eval.resources.get(idx).and_then(|v| v.as_ref())
    }

    /// Whether a named resource currently holds a placeholder rather than a settled answer.
    pub fn resource_is_placeholder(&self, name: &str) -> bool {
        let Some(idx) = self
            .plan
            .resources
            .iter()
            .position(|r| self.plan.str(r.name) == name)
        else {
            return false;
        };
        self.eval
            .resource_is_placeholder
            .get(idx)
            .copied()
            .unwrap_or(false)
    }

    /// The positional `Entry` value from this snapshot's router top.
    pub fn route_top_value(&self) -> Option<Value> {
        let router_slot = self.plan.router?;
        let routes = self.eval.routes.as_deref()?;
        let val = self.eval.slots.get(router_slot.0 as usize)?;
        let router = routes.router(val)?;
        let entry = exact_route::top(&router)?;
        Some(routes.entry_value(entry))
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
        let router_slot = self.plan.router?;
        let routes = self.eval.routes.as_deref()?;
        let val = self.eval.slots.get(router_slot.0 as usize)?;
        let router = routes.router(val)?;
        router
            .tabs
            .iter()
            .flat_map(|tab| &tab.stack)
            .find(|entry| entry.id == id)
            .map(|entry| entry.url.clone())
    }

    /// Location of the visit beneath visit `id` on the stack that holds it.
    pub fn location_beneath(&self, id: u64) -> Option<String> {
        let router_slot = self.plan.router?;
        let routes = self.eval.routes.as_deref()?;
        let val = self.eval.slots.get(router_slot.0 as usize)?;
        let router = routes.router(val)?;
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
        self.eval.eval_tracking_in(&self.plan, code, &[])
    }

    /// Evaluate `program.code(code)` in `node`'s committed lexical frame using `exact-core-eval`.
    pub fn eval_at(&self, node: Node, program: &Plan, code: Code) -> Result<Value, String> {
        let view = *self
            .core_to_kernel
            .get(&node)
            .ok_or_else(|| format!("no node {node} is mounted"))?;
        let frames = self
            .sites
            .get(&view)
            .map(|(_, f)| f.as_slice())
            .unwrap_or(&[]);
        self.eval.eval_in(program, code, frames)
    }

    /// Evaluate `code` in a snapshot `ViewId`'s committed lexical frame.
    pub fn eval_at_view(&self, view: ViewId, code: Code) -> Result<Value, String> {
        let frames = self
            .sites
            .get(&view)
            .map(|(_, f)| f.as_slice())
            .unwrap_or(&[]);
        self.eval.eval_in(&self.plan, code, frames)
    }

    /// Find the first mounted `CoreEngine` node whose `testId` prop equals `test_id`.
    pub fn find_by_test_id(&self, test_id: &str) -> Option<Node> {
        self.tree
            .find_by_test_id(test_id)
            .into_iter()
            .find_map(|id| self.kernel_to_core.get(&id).copied())
    }

    /// Handler event kinds declared on `view`'s authored node site.
    pub fn handlers_of_view(&self, view: ViewId) -> Vec<exact_plan::EventKind> {
        let Some((site, _)) = self.sites.get(&view) else {
            return Vec::new();
        };
        let node = self.plan.node(*site);
        node.handlers
            .iter()
            .map(|h| self.plan.handler(h).event)
            .collect()
    }
}

fn decode_tuple_modes(plan: &Plan, mut tuple: u32) -> Vec<(String, String)> {
    let mut out = Vec::with_capacity(plan.axes.len());
    for axis in plan.axes.iter().rev() {
        let vals: Vec<&str> = plan.str(axis.values).split('|').collect();
        let count = (vals.len() as u32).max(1);
        let idx = (tuple % count) as usize;
        tuple /= count;
        let axis_name = plan.str(axis.name).to_owned();
        let val_name = vals.get(idx).copied().unwrap_or_default().to_owned();
        out.push((axis_name, val_name));
    }
    out.reverse();
    out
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
        let authored = self.plan().clone();

        // Map committed root slots by name from the runtime session into authored slot indices.
        let mut runtime_slots: HashMap<&str, Value> = HashMap::new();
        for (i, slot) in self.plan.slots.iter().enumerate() {
            if slot.owner.is_none() {
                if let Some(v) = session.slot(SlotsId(i as u32)) {
                    runtime_slots.insert(self.plan.str(slot.name), v.clone());
                }
            }
        }
        let slots: Vec<Value> = authored
            .slots
            .iter()
            .map(|s| {
                if s.owner.is_none() {
                    runtime_slots
                        .get(authored.str(s.name))
                        .cloned()
                        .unwrap_or(Value::Unit)
                } else {
                    Value::Unit
                }
            })
            .collect();

        let mut resources = Vec::with_capacity(authored.resources.len());
        let mut resource_is_placeholder = Vec::with_capacity(authored.resources.len());
        let mut pending_resources = Vec::with_capacity(authored.resources.len());
        let mut current_resources = Vec::with_capacity(authored.resources.len());
        let mut failed_resources = Vec::with_capacity(authored.resources.len());
        let viewport = exact_plan_analysis::viewport::Viewport::default();
        for r in &authored.resources {
            let name = authored.str(r.name);
            let source = authored.str(r.source);
            if let Some((pending, _failed, current, value, failure)) =
                session.resource_snapshot(name)
            {
                let is_settled = session.resource_settled_value(name).is_some();
                resources.push(Some(value));
                resource_is_placeholder.push(!is_settled && failure.is_none());
                pending_resources.push(pending);
                current_resources.push(current);
                failed_resources.push(failure);
            } else if r.initial.len != 0 {
                resources.push(Value::from_bytes(authored.bytes(r.initial)).ok());
                resource_is_placeholder.push(false);
                pending_resources.push(false);
                current_resources.push(true);
                failed_resources.push(None);
            } else if source == exact_plan_analysis::viewport::SOURCE {
                let val = viewport_record(&authored, r.ty, viewport);
                resources.push(val);
                resource_is_placeholder.push(false);
                pending_resources.push(false);
                current_resources.push(true);
                failed_resources.push(None);
            } else {
                let placeholder =
                    exact_plan_analysis::resource_placeholder(&authored, r, &resources, false);
                let has_placeholder = placeholder.is_some();
                resources.push(placeholder);
                resource_is_placeholder.push(has_placeholder);
                pending_resources.push(false);
                current_resources.push(false);
                failed_resources.push(None);
            }
        }
        let mut pending_mutations = Vec::with_capacity(authored.mutations.len());
        let mut mutation_failures = Vec::with_capacity(authored.mutations.len());
        for m in &authored.mutations {
            let name = authored.str(m.name);
            if let Some((pending, failure)) = session.mutation_snapshot(name) {
                pending_mutations.push(pending);
                mutation_failures.push(failure);
            } else {
                pending_mutations.push(false);
                mutation_failures.push(Value::NONE);
            }
        }

        let routes = authored
            .router
            .is_some()
            .then(|| Routes::new(&authored).map(Rc::new))
            .transpose()?;
        let tail = authored
            .resource_pages
            .iter()
            .filter_map(|row| {
                let name = authored.str(authored.resource(row.resource).name);
                Some((row.resource.0 as usize, session.resource_tail(name)?))
            })
            .collect();
        let authored_arc = Arc::new(authored);
        let index = Rc::new(PlanIndex::new(Arc::clone(&authored_arc)));
        let mut eval = EvalState {
            slots,
            resources,
            resource_is_placeholder,
            pending_resources,
            tail,
            current_resources,
            failed_resources,
            pending_mutations,
            mutation_failures,
            routes,
            now_ms: session.now(),
            index: Rc::clone(&index),
            cached_derives: RefCell::new(vec![None; authored_arc.derives.len()]),
        };
        // Initialize owned (scoped/arm) slots from their plan initializers so expressions
        // inside mounted regions/component uses evaluate against real values.
        for (i, s) in authored_arc.slots.iter().enumerate() {
            if s.owner.is_some() && s.init.len > 0 {
                if let Ok(val) = eval.eval_in(&authored_arc, s.init, &[]) {
                    eval.slots[i] = val;
                }
            }
        }
        // Also populate local slots inside expanded component uses or regions from
        // their live session slots if available by name.
        for (i, slot) in self.plan.slots.iter().enumerate() {
            if slot.owner.is_some() {
                if let Some(v) = session.slot(SlotsId(i as u32)) {
                    let name = self.plan.str(slot.name);
                    for (ai, aslot) in authored_arc.slots.iter().enumerate() {
                        if aslot.owner.is_some() && authored_arc.str(aslot.name) == name {
                            eval.slots[ai] = v.clone();
                        }
                    }
                }
            }
        }

        let mut builder = Builder::new(&authored_arc, &index, &eval);
        builder.build_roots();

        let mut tree = StyleTree::new();
        if !builder.ops.is_empty() {
            tree.apply(&builder.ops)
                .map_err(|e| format!("dev style snapshot apply failed: {e}"))?;
        }

        // Pair CoreEngine Node IDs with snapshot ViewIds by (authored NodesId, row_keys) in tree order.
        let core = session.core();
        let reader = session.reader();
        let mut core_entries: HashMap<(u32, Vec<String>), Vec<(Node, exact_core::SlotId)>> =
            HashMap::new();
        let mut stack: Vec<exact_core::SlotId> =
            self.view.sites.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            if let Some((_, site)) = self.view.sites.site(core, id) {
                if site.declaration != exact_core_plan::lists::VIEW {
                    if let Some(node) = self.view.numbers.held(id).or_else(|| reader.number(id)) {
                        let keys = row_keys_for(core, id);
                        let orig = site.declaration;
                        core_entries
                            .entry((orig, keys))
                            .or_default()
                            .push((node, id));
                    }
                }
            }
            let order = reader.child_order(id);
            for i in (0..order.len()).rev() {
                if let Some(child) = order.get(i) {
                    stack.push(child);
                }
            }
        }

        let mut snap_entries: HashMap<(u32, Vec<String>), Vec<ViewId>> = HashMap::new();
        let mut rstack = tree.roots();
        rstack.reverse();
        while let Some(view) = rstack.pop() {
            let Some(shown) = tree.node(view) else {
                continue;
            };
            if let Some((site, frames)) = builder.sites.get(&view) {
                let keys = frames
                    .iter()
                    .filter_map(|frame| match frame.as_ref() {
                        DevFrame::Row { key, .. } => Some(key.clone()),
                        _ => None,
                    })
                    .collect();
                snap_entries.entry((site.0, keys)).or_default().push(view);
            }
            rstack.extend(shown.children().into_iter().rev());
        }

        let mut core_to_kernel = HashMap::new();
        let mut kernel_to_core = HashMap::new();
        let mut live_overrides = Vec::new();
        for (key, core_nodes) in core_entries {
            if let Some(snap_nodes) = snap_entries.get(&key) {
                for ((c, slot_id), r) in core_nodes.into_iter().zip(snap_nodes.iter().copied()) {
                    core_to_kernel.insert(c, r);
                    kernel_to_core.insert(r, c);
                    if let Some(row) = reader.get(slot_id) {
                        if let Ok(Some(value)) = row
                            .properties
                            .owned(exact_core::scene_delta::StringProperty::Value)
                        {
                            live_overrides.push(Op::SetProp {
                                id: r,
                                prop: exact_kernel_style::PropId::Value,
                                value: exact_kernel_style::PropValue::Str(value.into()),
                            });
                        }
                        if let Ok(text) = row.text.try_string() {
                            if !text.is_empty()
                                && tree.node(r).is_some_and(|n| {
                                    n.props.str(exact_kernel_style::PropId::Text)
                                        != Some(text.as_str())
                                })
                            {
                                live_overrides.push(Op::SetProp {
                                    id: r,
                                    prop: exact_kernel_style::PropId::Text,
                                    value: exact_kernel_style::PropValue::Str(text.into()),
                                });
                            }
                        }
                    }
                }
            }
        }
        if !live_overrides.is_empty() {
            let _ = tree.apply(&live_overrides);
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

        Ok(DevStyleSnapshot {
            plan: authored_arc,
            tree,
            core_to_kernel,
            kernel_to_core,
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
    let routes = match cached_routes {
        Some(r) => Some(r),
        None => plan
            .router
            .is_some()
            .then(|| Routes::new(plan).map(Rc::new))
            .transpose()?,
    };
    let (resources, resource_is_placeholder) = static_resources(plan);
    let pending_resources = resource_is_placeholder.clone();
    let current_resources = resource_is_placeholder.iter().map(|p| !*p).collect();
    let mut eval = EvalState {
        slots: vec![Value::Unit; plan.slots.len()],
        resources,
        resource_is_placeholder,
        pending_resources,
        current_resources,
        tail: HashMap::new(),
        failed_resources: vec![None; plan.resources.len()],
        pending_mutations: vec![false; plan.mutations.len()],
        mutation_failures: vec![Value::NONE; plan.mutations.len()],
        routes,
        now_ms: 0.0,
        index: Rc::clone(index),
        cached_derives: RefCell::new(vec![None; plan.derives.len()]),
    };
    if let (Some(router_slot), Some(r)) = (plan.router, eval.routes.as_deref()) {
        let initial = r.launch(url).or_else(|_| r.launch("/"))?;
        eval.slots[router_slot.0 as usize] = initial;
    }
    for (i, s) in plan.slots.iter().enumerate() {
        if Some(SlotsId(i as u32)) != plan.router && s.init.len > 0 {
            if let Ok(val) = eval.eval_in(plan, s.init, &[]) {
                eval.slots[i] = val;
            }
        }
    }
    for &(name, ref val) in slot_overrides {
        for (i, s) in plan.slots.iter().enumerate() {
            if s.owner.is_none() && plan.str(s.name) == name {
                eval.slots[i] = val.clone();
            }
        }
    }
    let mut builder = Builder::new(plan, index, &eval);
    builder.build_roots();
    let mut tree = StyleTree::new();
    if !builder.ops.is_empty() {
        tree.apply(&builder.ops)
            .map_err(|e| format!("static style tree apply failed: {e}"))?;
    }
    let mut core_to_kernel = HashMap::new();
    let mut kernel_to_core = HashMap::new();
    for &view in builder.sites.keys() {
        core_to_kernel.insert(view, view);
        kernel_to_core.insert(view, view);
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
    Ok(DevStyleSnapshot {
        plan: Arc::clone(plan),
        tree,
        core_to_kernel,
        kernel_to_core,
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

/// Project a static [`Plan`] (at its initial state, or with explicit root slot overrides) into a
/// [`DevStyleSnapshot`] without booting `CoreEngine`.
pub fn project_static_snapshot(
    plan: &Plan,
    slot_overrides: &[(&str, Value)],
) -> Result<DevStyleSnapshot, String> {
    project_static_snapshot_at(plan, "/", None, slot_overrides)
}

#[test]
fn views_in_one_row_share_a_frame() {
    let plan = contract::compile(
        r#"component App:
  view:
    column:
      for item in ["a", "b"] key=item:
        column testId=item:
          text item
"#,
    )
    .unwrap();
    let snapshot = project_static_snapshot(&plan, &[]).unwrap();
    let frame = |view| -> &DevFrame { snapshot.sites[&view].1.last().unwrap() };
    let a = snapshot.find_views_by_test_id("a")[0];
    let b = snapshot.find_views_by_test_id("b")[0];
    let child = snapshot.view_node(a).unwrap().children()[0];
    assert!(std::ptr::eq(frame(a), frame(child)));
    assert!(!std::ptr::eq(frame(a), frame(b)));
}
