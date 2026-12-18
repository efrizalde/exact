//! Document-ordered nodes and regions in the lexical frame that owns them.
use super::{Budget, Region};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::rc::Rc;
use exact_core::keyed::{
    instances::{Context, Instances, LocalWrites},
    schedule::{Group, Place, Site, Topology},
    tree::{Declarations, Node},
};
use exact_core::{layout_seam::LayoutKind, scene_delta::Field};
use exact_core_eval::{run, ReadSite, Scope, Step, Trap};
use exact_plan::{BindingsId, NodesId, Opcode, Plan, RegionKind, SlotsId, Value};

mod components;
mod leaves;
pub use components::{component_fills, component_scopes, Call, ComponentScope};
pub use leaves::{LeafBinding, LeafBindingPlan};

type Body = Vec<Step>;
pub struct Template {
    tree: Topology,
    nodes: Declarations<BindingsId>,
    scopes: Vec<ComponentScope>,
}
pub type Render = fn(
    &Forest,
    &Plan,
    &mut dyn Scope,
    &Instances<Value>,
    &LocalWrites<Value>,
) -> Result<(Vec<Node<Value>>, Instances<Value>), Trap>;

pub struct Forest {
    tree: Topology,
    nodes: Declarations<(BindingsId, Body)>,
    regions: Vec<Region>,
    calls: Vec<Rc<Call>>,
    initializers: Vec<Vec<(SlotsId, Body)>>,
    stateful: bool,
    fill_callers: Vec<bool>,
}
type Lower = fn(&[u8]) -> Result<Body, String>;
/// Where a branch renders: its region, which arm, the path of its site and its key.
#[derive(Clone, Copy)]
struct Arm<'a> {
    region: u32,
    branch: usize,
    path: &'a str,
    key: &'a str,
}
/// An occurrence of a keyed region: its identity among the region's keys, its item, the
/// bytes its key charges to the render's budget, and whether its key read nothing but its
/// item and index.
#[derive(Clone)]
pub struct Keyed {
    pub identity: String,
    pub key: Value,
    pub item: Value,
    pub bytes: usize,
    pub own: bool,
}

/// What an earlier render kept of a keyed region's occurrences, by index.
pub trait Kept {
    /// The identity kept at `index`, when it was given the same `key`.
    fn identity(&self, index: usize, key: &Value) -> Option<String>;
    /// The bytes of the key kept at `index`, when `item` is the item kept there, one
    /// allocation, under a key that read nothing but its item and index: that key and its
    /// identity stand without running it.
    fn stands(&self, index: usize, item: &Value) -> Option<usize>;
    /// The identity kept at `index`, which an earlier answer named.
    fn at(&self, index: usize) -> &str;
    /// Distinct kept rows suitable for structural matching. An append
    /// preserves every position, including for bodies that read the index.
    fn unique_len(&self, _appending: bool) -> Option<usize> {
        None
    }
    /// The old index of `identity` among the kept occurrences, if present.
    fn identity_index(&self, _: &str) -> Option<usize> {
        None
    }
}
/// No earlier render: every key runs.
pub struct Fresh;
impl Kept for Fresh {
    fn identity(&self, _: usize, _: &Value) -> Option<String> {
        None
    }
    fn stands(&self, _: usize, _: &Value) -> Option<usize> {
        None
    }
    fn at(&self, _: usize) -> &str {
        unreachable!("a fresh render names no kept identity")
    }
}

/// A keyed region's occurrences: `len` items, and each whose key ran, by index; every
/// other index holds the occurrence kept there, whose key and identity stand. When `runs`
/// is `Some`, each `(old_start, new_start, count)` names a contiguous run of surviving
/// occurrences whose keys depend only on their items.
pub struct Occurrences {
    pub len: usize,
    pub keyed: Vec<(usize, Keyed)>,
    pub runs: Option<Vec<(usize, usize, usize)>>,
}
/// A fill restores the caller's bindings and the enclosing items a list
/// window will replay when it scrolls (LLP 1243.002 D2).
struct SlotLink<'a> {
    def: u32,
    use_id: exact_plan::ComponentUsesId,
    slot_arm: Option<u32>,
    context: &'a Context<Value>,
    caller: ScopePath<'a>,
}

struct ComponentCall<'a> {
    body: Group,
    path: String,
    frame: super::ComponentFrame<'a>,
    link: ComponentLink<'a>,
}

struct ComponentLink<'a> {
    frame: Link<'a>,
    call: Option<SlotLink<'a>>,
}

#[derive(Clone, Copy, Default)]
struct ScopePath<'a> {
    chain: Option<&'a Link<'a>>,
    call: Option<&'a SlotLink<'a>>,
}

impl<'a> ScopePath<'a> {
    fn enter(link: &'a ComponentLink<'a>) -> Self {
        Self {
            chain: Some(&link.frame),
            call: link.call.as_ref(),
        }
    }

    fn fill(self, def: u32, hook: Option<&dyn Sole>) -> Option<(&'a Context<Value>, u32, Self)> {
        let link = core::iter::successors(self.call, |link| link.caller.call)
            .find(|link| link.def == def)?;
        let arm = link.slot_arm?;
        if let Some(hook) = hook {
            hook.entered_fill();
        }
        Some((link.context, arm, link.caller))
    }

    fn site(self, region: u32, node: String, context: &Context<Value>) -> SoleSite {
        let mut frames = Vec::new();
        for link in core::iter::successors(self.chain, |link| link.up) {
            frames.push(link.frame.clone());
        }
        frames.reverse();
        SoleSite {
            region,
            path: format!("{node}/0"),
            node,
            frames,
            context: context.clone(),
            call: self.call.map(|link| link.use_id),
        }
    }
}

/// Restores a caller's [`Context`] while delegating global/root reads to `base` when rendering
/// a `slot` fill inside a framed component body (`LLP 1243.002` D1/D2).
pub(crate) struct CallerScope<'a> {
    pub(crate) context: &'a Context<Value>,
    pub(crate) base: &'a mut dyn Scope,
    pub(crate) track_owned: bool,
}

impl Scope for CallerScope<'_> {
    fn component_prop(
        &mut self,
        plan: &Plan,
        derive: u32,
        pc: usize,
        depth: usize,
    ) -> Result<Option<Value>, Trap> {
        if let Some(v) = self.context.component_prop(derive) {
            return Ok(Some(v.clone()));
        }
        self.base.component_prop(plan, derive, pc, depth)
    }
    fn slot(&mut self, id: SlotsId, pc: usize) -> Result<Value, Trap> {
        super::read_slot(self.context, self.base, self.track_owned, id, pc)
    }
    fn derive(&mut self, id: u32, pc: usize) -> Result<Value, Trap> {
        self.base.derive(id, pc)
    }
    fn resource(
        &mut self,
        index: u32,
        part: exact_core_eval::ResourcePart,
        pc: usize,
    ) -> Result<Value, Trap> {
        self.base.resource(index, part, pc)
    }
    fn mutation(&mut self, index: usize, failed: bool, pc: usize) -> Result<Value, Trap> {
        self.base.mutation(index, failed, pc)
    }
    fn resource_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
        self.base.resource_failure(index, pc)
    }
    fn mutation_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
        self.base.mutation_failure(index, pc)
    }
    fn executable(&self, id: u32) -> Option<alloc::rc::Rc<[Step]>> {
        self.base.executable(id)
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        self.context.cut(region)
    }
    fn clock(&mut self) -> Option<f64> {
        self.base.clock()
    }
    fn routes(&self) -> Option<&exact_core_eval::routes::Routes> {
        self.base.routes()
    }
    fn refuse(&mut self, intent: &str, message: &str) {
        self.base.refuse(intent, message)
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.context
            .bound(depth)
            .cloned()
            .ok_or(Trap::BadScope { pc, depth })
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.context
            .item(depth)
            .map(|(v, _)| v.clone())
            .ok_or(Trap::BadScope { pc, depth })
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.context
            .item(depth)
            .map(|(_, i)| Value::Number(i as f64))
            .ok_or(Trap::BadScope { pc, depth })
    }
    fn reads(&mut self) -> Option<&mut alloc::collections::BTreeSet<usize>> {
        self.base.reads()
    }
}

/// The frame of an enclosing arm: its region, item, index and lexical context.
#[derive(Clone)]
pub struct Enclosing {
    pub region: u32,
    pub value: Option<Value>,
    pub index: Option<usize>,
    pub context: Context<Value>,
    /// A lazy argument runs only when a re-entered row reads the prop.
    pub lazy: Option<Rc<Call>>,
}
/// The enclosing frames as a render descends, innermost first.
pub struct Link<'a> {
    frame: Enclosing,
    up: Option<&'a Link<'a>>,
}
/// A keyed region that is a node's only content, met inside an occurrence: its region,
/// the path of its site, its enclosing frames from the outermost, and its context.
#[derive(Clone)]
pub struct SoleSite {
    pub region: u32,
    pub node: String,
    pub path: String,
    pub frames: Vec<Enclosing>,
    pub context: Context<Value>,
    pub call: Option<exact_plan::ComponentUsesId>,
}

impl SoleSite {
    pub fn literal_argument(&self, p: &Plan, derive: u32) -> bool {
        let Some(id) = self.call else { return false };
        let caller = p.component_use(id);
        derive
            .checked_sub(p.component_def(caller.def).props.start)
            .and_then(|i| caller.args.iter().nth(i as usize))
            .is_some_and(|arg| is_literal_code(p.code(p.arg(arg).expr)))
    }
}
/// Renders a keyed region that is a node's only content, so that its caller can keep it:
/// the node's children and the bytes they charge.
pub trait Sole {
    /// A window has its own renderer. Ordinary rows stay with a parent
    /// that supplies a panel gate or a component scope.
    fn keeps(&self, plan: &Plan, region: u32, needs_parent: bool) -> bool;
    fn tracks_owned(&self) -> bool;
    /// A window can keep the first style that reads cells separately from its children.
    fn row_style(&mut self, _region: u32) -> Option<&mut Option<RowStyle>> {
        None
    }
    /// A window row can read an enclosing item directly through the fill's caller.
    fn entered_fill(&self);
    fn keeps_window(&self, region: u32) -> bool;
    fn begin(&mut self);

    /// Charge the enclosing traversal before it evaluates the next site.
    fn charge_outer(&mut self, p: &Plan, bytes: usize) -> Result<(), Trap>;
    fn release_outer(&mut self, bytes: usize);
    fn panel_facts(&mut self, facts: Box<dyn core::any::Any>);
    fn collects_panel_facts(&self) -> bool;
    /// The panel facts of the rows of the window at the node `node`, as this render leaves
    /// them; none where the hook keeps no windows.
    fn window_facts(&self, _node: &str) -> Option<Vec<&dyn core::any::Any>> {
        None
    }
    fn selects_panels(&self) -> bool;
    fn placed(&mut self, key: &str, id: exact_core::SlotId) -> bool;
    fn replaced(&mut self, ids: &[exact_core::SlotId]);
    fn retiring(&mut self, ids: &[exact_core::SlotId]);
    /// The nodes of occurrences about to render again: their kept regions' charges are
    /// spent before any of them renders.
    fn released(&mut self, _: &[exact_core::SlotId]) {}
    /// Whether kept regions wait to be visited in document order.
    fn schedules(&self) -> bool {
        false
    }
    fn before_kept(
        &mut self,
        plan: &Plan,
        node: exact_core::SlotId,
        scope: &mut dyn Scope,
        turn: &exact_core::Turn<'_>,
    ) -> Result<(), Trap>;

    fn render(
        &mut self,
        forest: &Forest,
        site: SoleSite,
        p: &Plan,
        scope: &mut dyn Scope,
        writes: &LocalWrites<Value>,
        live: &mut Instances<Value>,
    ) -> Result<(Vec<Node<Value>>, usize), Trap>;
}
pub type Hook<'h> = Option<&'h mut dyn Sole>;

/// Run `f` in the scope `frames` enclose, outermost first, over `scope`.
pub fn within<T>(
    frames: &[Enclosing],
    scope: &mut dyn Scope,
    f: impl FnOnce(&mut dyn Scope) -> T,
) -> T {
    within_tracking(frames, scope, false, f)
}

pub(crate) fn within_tracking<T>(
    frames: &[Enclosing],
    scope: &mut dyn Scope,
    track_owned: bool,
    f: impl FnOnce(&mut dyn Scope) -> T,
) -> T {
    match frames.split_first() {
        None => f(scope),
        Some((e, rest)) => {
            if let Some(call) = &e.lazy {
                let mut frame = call.frame(e.region, &e.context, scope, track_owned, None);
                return within_tracking(rest, &mut frame, track_owned, f);
            }
            let mut item = super::Item {
                region: Some(e.region),
                value: e.value.as_ref(),
                index: e.index,
                outer: scope,
                context: e.context.clone(),
                initializing: Default::default(),
                track_owned,
                track: None,
            };
            within_tracking(rest, &mut item, track_owned, f)
        }
    }
}

/// Inputs supplied by a window's caller outside the ordinary cell subscriptions.
pub enum WindowRead {
    Prop(u32),
    Enclosing,
}

/// Observe reads that cross the window boundary without adding a lexical frame.
pub fn window_inputs<T>(
    context: &Context<Value>,
    scope: &mut dyn Scope,
    record: &dyn Fn(WindowRead),
    f: impl FnOnce(&mut dyn Scope) -> T,
) -> T {
    f(&mut super::Item::inputs(context, scope, Some(record)))
}

/// The frame address of the occurrence keyed `key` of the region at `path`: the path, the
/// key's length and the key, with a colon after each of the first two.
pub fn address(path: &str, key: &str) -> String {
    let mut out = String::with_capacity(path.len() + key.len() + 6);
    out.push_str(path);
    out.push(':');
    push_decimal(&mut out, key.len());
    out.push(':');
    out.push_str(key);
    out
}

/// Enclosing identities in order. An identity may contain path delimiters.
pub fn occurrences(mut address: &str) -> impl Iterator<Item = &str> {
    core::iter::from_fn(move || {
        while let Some(position) = address.strip_prefix('/') {
            let digits = position.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                return None;
            }
            address = &position[digits..];
        }
        let (length, rest) = address.strip_prefix(':')?.split_once(':')?;
        let len = length.parse::<usize>().ok()?;
        let identity = rest.get(..len)?;
        address = &rest[len..];
        Some(identity)
    })
}

/// `n` in decimal, appended to `out`.
fn push_decimal(out: &mut String, mut n: usize) {
    let mut digits = [b'0'; 20];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] += (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend(digits[at..].iter().map(|&d| char::from(d)));
}

/// One direct binding of a window row, before theme resolution.
pub struct RowStyle {
    declaration: u32,
    binding: BindingsId,
    value: Value,
    pub reads: alloc::collections::BTreeSet<usize>,
}

impl RowStyle {
    // Keep these reads separate until the rest of the row has run. A later
    // field or branch can read the same cell independently.
    fn capture(
        slot: &mut Option<Self>,
        scope: &mut dyn Scope,
        declaration: u32,
        binding: BindingsId,
        value: &Value,
    ) {
        let reads = scope.reads().unwrap();
        if !reads.is_empty() {
            *slot = Some(Self {
                declaration,
                binding,
                value: value.clone(),
                reads: core::mem::take(reads),
            });
        }
    }

    /// A different branch may return the same value but read different cells.
    pub fn unchanged(
        &self,
        forest: &Forest,
        p: &Plan,
        scope: &mut dyn Scope,
        site: &SoleSite,
        item: &Value,
        index: usize,
    ) -> bool {
        let Some((_, (_, body))) = forest
            .nodes
            .fields(self.declaration)
            .and_then(|fields| fields.iter().find(|(_, (id, _))| *id == self.binding))
        else {
            return false;
        };
        let Some(reads) = scope.reads() else {
            return false;
        };
        let earlier = core::mem::take(reads);
        let mut frame = super::Item {
            context: site.context.clone(),
            track_owned: true,
            ..super::Item::row(scope, Some(site.region), item, index)
        };
        let value = run(body, p, &mut frame);
        let reads = scope.reads().unwrap();
        let same = *reads == self.reads;
        *reads = earlier;
        same && value.is_ok_and(|v| exact_core_eval::equivalent(&self.value, &v))
    }
}

/// One occurrence rendered on its own.
pub struct Rendered {
    pub nodes: Vec<Node<Value>>,
    pub reads: alloc::collections::BTreeSet<usize>,
    pub bytes: usize,
}
/// The single keyed collection occupies this interval among its parent's children.
/// Synthetic `component_defs` carrier regions are excluded, while static `component_uses`
/// (`u.arm.is_none()`) enter the common interval so component-only and mixed plans mount
/// through the same keyed forest (`LLP 1243.002` D2).
pub fn interval(p: &Plan) -> Option<exact_core::keyed::schedule::Interval<NodesId>> {
    outer_interval(p, &p.component_regions())
}

fn outer_interval(
    p: &Plan,
    skip: &[bool],
) -> Option<exact_core::keyed::schedule::Interval<NodesId>> {
    let regions = p
        .regions
        .iter()
        .enumerate()
        .filter(|(i, r)| r.arm.is_none() && !skip[*i])
        .map(|(_, r)| (r.parent, r.order));
    let uses = p
        .component_uses
        .iter()
        .filter(|u| u.arm.is_none())
        .map(|u| (u.parent, u.order));
    exact_core::keyed::schedule::Interval::common(regions.chain(uses), |id| {
        let n = p.node(id);
        (n.parent, n.order)
    })
}

/// The layout parent of a declaration. An arm root contributes children
/// directly to the enclosing region's parent. For a node inside a compiled-once
/// component def carrier arm, returns the parent of the first use site (or `None`).
pub fn layout_parent(p: &Plan, n: &exact_plan::NodesRow) -> Option<NodesId> {
    p.layout_parent(n)
}

impl Template {
    pub fn declared(
        p: &Plan,
        scopes: Vec<ComponentScope>,
        kind: impl Fn(&exact_plan::NodesRow) -> Option<LayoutKind>,
        field: impl Fn(&exact_plan::BindingsRow) -> Result<Option<Field>, &'static str>,
    ) -> Result<Self, &'static str> {
        if scopes.len() != p.component_uses.len() {
            return Err("components.unlinked");
        }
        let skip_regions = p.component_regions();
        let span = outer_interval(p, &skip_regions)
            .ok_or("regions.container")?
            .map(|id| id.0);
        let root = p.node(NodesId(span.parent));
        use LayoutKind as K;
        const CONTAINERS: &[K] = &[
            K::Container,
            K::Scroll,
            K::Button,
            K::ButtonBox,
            K::Link,
            K::Table,
            K::TableCaption,
            K::TableHead,
            K::TableBody,
            K::TableFoot,
            K::TableRow,
            K::TableCell,
            K::Popover,
            K::Canvas,
            K::Svg,
        ];
        if root.arm.is_some() || !kind(&root).is_some_and(|k| CONTAINERS.contains(&k)) {
            return Err("regions.container");
        }
        let place = |arm: Option<exact_plan::ArmsId>, parent: Option<NodesId>, order| Place {
            arm: arm.map(|id| id.0),
            parent: parent.map(|id| id.0),
            order,
        };
        let places = p
            .nodes
            .iter()
            .map(|row| place(row.arm, row.parent, row.order))
            .collect::<Vec<_>>();
        let regions = p
            .regions
            .iter()
            .map(|row| place(row.arm, row.parent, row.order))
            .collect::<Vec<_>>();
        let uses = p
            .component_uses
            .iter()
            .map(|row| place(row.arm, row.parent, row.order))
            .collect::<Vec<_>>();
        let slots = p
            .component_slots
            .iter()
            .map(|row| place(row.arm, row.parent, row.order))
            .collect::<Vec<_>>();
        let tree = Topology::with_uses(span, &places, &regions, &uses, &slots, &skip_regions)?;
        if p.regions.iter().enumerate().any(|(i, r)| {
            !skip_regions[i]
                && !matches!(
                    (r.kind, r.arms.len),
                    (RegionKind::When, 1 | 2) | (RegionKind::Match, 2) | (RegionKind::Each, 1)
                )
        }) {
            return Err("regions.arm-shape");
        }
        let sites = tree.descendants_with_uses(
            |i| {
                let a = p.regions[i as usize].arms;
                a.start..a.start + a.len
            },
            |use_idx| {
                let Some(u) = p.component_uses.get(use_idx as usize) else {
                    return (None, None);
                };
                let def_arm = Some(p.component_def(u.def).arm.0);
                let slot_arm = scopes[use_idx as usize].slot_arm.map(|a| a.0);
                (def_arm, slot_arm)
            },
        )?;
        let nodes = Declarations::new(sites, |id| {
            let n = p.node(NodesId(id));
            let kind = kind(&n).ok_or("regions.arm-shape")?;
            let mut fields = Vec::new();
            for b in n.bindings.iter() {
                if let Some(f) = field(&p.binding(b))? {
                    f.push_binding(&mut fields, (f, b));
                }
            }
            Ok::<_, &'static str>((kind, fields))
        })?;
        Ok(Self {
            tree,
            nodes,
            scopes,
        })
    }
    pub fn lower_forest(self, p: &Plan, lower: Lower) -> Result<Forest, String> {
        let nodes = self
            .nodes
            .compile(|id| lower(p.code(p.binding(id).expr)).map(|body| (id, body)))?;
        let regions = p
            .regions
            .iter()
            .map(|r| {
                // A settled slot or derive, read whole, holds no number that is not finite.
                let held = match *p.code(r.subject) {
                    [load, a, b, c, d, end] if end == Opcode::Return as u8 => {
                        let id = u32::from_le_bytes([a, b, c, d]);
                        load == Opcode::LoadSlot as u8
                            || (load == Opcode::LoadDerive as u8
                                && p.derives.get(id as usize).is_some_and(|d| !d.unsettled))
                    }
                    _ => false,
                };
                Ok(Region {
                    computed: !held,
                    subject: lower(p.code(r.subject))?,
                    key: (r.kind == RegionKind::Each)
                        .then(|| lower(p.code(r.key)))
                        .transpose()?,
                })
            })
            .collect::<Result<_, String>>()?;
        let mut initializers = vec![Vec::new(); p.arms.len()];
        for (i, s) in p.slots.iter().enumerate() {
            if let Some(arm) = s.owner {
                initializers[arm.0 as usize].push((SlotsId(i as u32), lower(p.code(s.init))?));
            }
        }
        let calls = components::lower_calls(p, lower, &self.scopes)?;
        let stateful = initializers.iter().any(|v| !v.is_empty())
            || p.nodes
                .iter()
                .any(|n| n.arm.is_some() && !n.handlers.is_empty());
        Ok(Forest {
            tree: self.tree,
            nodes,
            regions,
            calls,
            initializers,
            stateful,
            fill_callers: if stateful {
                Vec::new()
            } else {
                fill_callers(p, &self.scopes)
            },
        })
    }
}

// A stateless fill reads its caller's enclosing items and match payloads.
fn fill_callers(p: &Plan, scopes: &[ComponentScope]) -> Vec<bool> {
    let mut marked = Vec::new();
    for (caller, scope) in p.component_uses.iter().zip(scopes) {
        let (Some(start), Some(_)) = (caller.arm, scope.slot_arm) else {
            continue;
        };
        if marked.is_empty() {
            marked.resize(p.arms.len(), false);
        }
        for arm in core::iter::successors(Some(start), |&a| p.region(p.arm(a).region).arm) {
            let caller = &mut marked[arm.0 as usize];
            if *caller {
                break;
            }
            *caller = true;
        }
    }
    marked
}

impl Forest {
    fn scoped(&self, arm: usize) -> bool {
        self.stateful || self.fill_callers.get(arm) == Some(&true)
    }

    pub fn render(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        hook: &mut Hook<'_>,
    ) -> Result<(Vec<Node<Value>>, Instances<Value>), Trap> {
        let mut live = Instances::default();
        let mut rows = Vec::new();
        let mut budget = Budget(0);
        self.append(
            self.tree.root,
            "",
            p,
            scope,
            &Context::default(),
            previous,
            writes,
            &mut live,
            &mut rows,
            &mut budget,
            hook,
            ScopePath::default(),
        )?;
        Ok((rows, live))
    }
    /// One branch of a region at `path`, keyed `key`, in its frame: the arm's state and
    /// its nodes, appended to `rows`.
    #[allow(clippy::too_many_arguments)]
    fn arm(
        &self,
        at: Arm<'_>,
        p: &Plan,
        frame: &mut super::Item<'_>,
        context: &Context<Value>,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        live: &mut Instances<Value>,
        rows: &mut Vec<Node<Value>>,
        budget: &mut Budget,
        hook: &mut Hook<'_>,
        slots: ScopePath<'_>,
    ) -> Result<(), Trap> {
        frame.track_owned = hook.as_deref().is_some_and(Sole::tracks_owned);
        let i = at.region as usize;
        let Some(arm) = p.regions[i].arms.iter().nth(at.branch) else {
            return Ok(());
        };
        let prefix = address(at.path, at.key);
        budget.charge(prefix.len(), &self.regions[i].subject)?;
        if let Some(keep) = hook.as_deref_mut() {
            keep.charge_outer(p, prefix.len())?;
        }
        let next = arm.0 as usize;
        frame.context = if self.scoped(next) {
            live.enter_in(
                previous,
                writes,
                context,
                prefix.clone(),
                frame.value.cloned(),
                frame.index,
                Some(at.region),
                || {
                    for (slot, body) in &self.initializers[next] {
                        let value = exact_core_eval::run(body, p, frame)?;
                        let ty = p.slot(*slot).ty;
                        if !value.conforms(p, ty) {
                            return Err(Trap::SlotValue {
                                slot: slot.0 as usize,
                                typed: value.typed(p, ty),
                            });
                        }
                        frame.initializing.insert(slot.0, value);
                    }
                    Ok(core::mem::take(&mut frame.initializing))
                },
            )?
        } else {
            context.clone()
        };
        let context = frame.context.clone();
        // The enclosing frames are recorded only for a render that keeps nested regions.
        let link = hook.is_some().then(|| Link {
            frame: Enclosing {
                region: at.region,
                value: frame.value.cloned(),
                index: frame.index,
                context: context.clone(),
                lazy: None,
            },
            up: slots.chain,
        });
        self.append(
            Group::Arm(arm.0),
            &prefix,
            p,
            frame,
            &context,
            previous,
            writes,
            live,
            rows,
            budget,
            hook,
            ScopePath {
                chain: link.as_ref(),
                ..slots
            },
        )
    }

    /// The root's keyed region when the root holds exactly that region: its rows can then
    /// be rendered and kept one occurrence at a time.
    pub fn rows_region(&self) -> Option<u32> {
        self.sole(self.tree.root)
    }
    /// The keyed region that is a group's only content.
    fn sole(&self, group: Group) -> Option<u32> {
        match self.tree.children(group) {
            [(_, Site::Branch(i))] if self.regions[*i as usize].key.is_some() => Some(*i),
            _ => None,
        }
    }

    /// The occurrences of the root's keyed region `region` in the current state: each
    /// item with its identity and the bytes its key charges, in order. The cells the
    /// subject reads are the scope's reads. `kept` names the identity an earlier render
    /// gave a key at an index, which spares typing and counting the keys while they recur,
    /// and the items whose keys stand.
    pub fn occurrences(
        &self,
        region: u32,
        p: &Plan,
        scope: &mut dyn Scope,
        kept: &dyn Kept,
    ) -> Result<Occurrences, Trap> {
        self.charged_occurrences(region, p, scope, kept, |_| Ok(()))
    }

    /// Key the suffix of a page turn that preserves every earlier item.
    /// A collision still needs the ordinary occurrence numbering pass.
    #[allow(clippy::too_many_arguments)]
    pub fn appended(
        &self,
        region: u32,
        p: &Plan,
        scope: &mut dyn Scope,
        kept: &dyn Kept,
        len: usize,
        bytes: usize,
        suffix: &[Value],
    ) -> Result<Option<Occurrences>, Trap> {
        let program = &self.regions[region as usize];
        let Some(key) = &program.key else {
            return Ok(None);
        };
        if !delivered::own(p.code(p.regions[region as usize].key)) {
            return Ok(None);
        }
        program
            .append_keys(
                suffix,
                key,
                p,
                scope,
                region,
                kept,
                len,
                Budget(bytes),
                &mut |_| Ok(()),
            )
            .map_err(|e| e.at(ReadSite::Region(region)))
    }

    /// [`Forest::occurrences`], each key's bytes passed to `charge` as the key is read,
    /// before the next key runs.
    pub(crate) fn charged_occurrences(
        &self,
        region: u32,
        p: &Plan,
        scope: &mut dyn Scope,
        kept: &dyn Kept,
        mut charge: impl FnMut(usize) -> Result<(), Trap>,
    ) -> Result<Occurrences, Trap> {
        self.regions[region as usize]
            .occurrences_with_runs(p, scope, region, kept, &mut charge)
            .map_err(|e| e.at(ReadSite::Region(region)))
    }

    /// One occurrence of the keyed region `region` at `index`, the region's site at `path`
    /// in the enclosing `context`: its nodes at the region's parent, the cells it read and
    /// the bytes it charged. Its live frames and handler sites go into `live`; a keyed
    /// region can render through `hook` when it can replay its enclosing scope.
    #[allow(clippy::too_many_arguments)]
    pub fn occurrence(
        &self,
        region: u32,
        path: &str,
        context: &Context<Value>,
        p: &Plan,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        live: &mut Instances<Value>,
        keyed: &Keyed,
        index: usize,
        hook: &mut Hook<'_>,
    ) -> Result<Rendered, Trap> {
        let earlier = scope.reads().map(core::mem::take);
        let mut frame = super::Item {
            context: context.clone(),
            ..super::Item::row(scope, Some(region), &keyed.item, index)
        };
        let mut rows = Vec::new();
        let mut budget = Budget(0);
        let at = Arm {
            region,
            branch: 0,
            path,
            key: &keyed.identity,
        };
        let result = (|| {
            if let Some(keep) = hook.as_deref_mut() {
                keep.charge_outer(p, keyed.bytes)?;
            }
            self.arm(
                at,
                p,
                &mut frame,
                context,
                previous,
                writes,
                live,
                &mut rows,
                &mut budget,
                hook,
                ScopePath::default(),
            )
        })();
        let reads = match (scope.reads(), earlier) {
            (Some(now), Some(mut earlier)) => {
                let mine = core::mem::take(now);
                earlier.extend(mine.iter().copied());
                *now = earlier;
                mine
            }
            _ => Default::default(),
        };
        result.map_err(|e| e.at(ReadSite::Region(region)))?;
        Ok(Rendered {
            nodes: rows,
            reads,
            bytes: budget.0 + keyed.bytes,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn append(
        &self,
        at: Group,
        prefix: &str,
        p: &Plan,
        scope: &mut dyn Scope,
        context: &Context<Value>,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        live: &mut Instances<Value>,
        rows: &mut Vec<Node<Value>>,
        budget: &mut Budget,
        hook: &mut Hook<'_>,
        slots: ScopePath<'_>,
    ) -> Result<(), Trap> {
        for (position, (_, site)) in self.tree.children(at).iter().enumerate() {
            let mut path = String::with_capacity(prefix.len() + 4);
            path.push_str(prefix);
            path.push('/');
            push_decimal(&mut path, position);
            match site {
                Site::Node(id) => {
                    if !p.node(NodesId(*id)).handlers.is_empty() {
                        live.bind(path.clone(), *id, context);
                    }
                    budget.charge(path.len(), &[])?;
                    if let Some(keep) = hook.as_deref_mut() {
                        keep.charge_outer(p, path.len())?;
                    }
                    let watch = match at {
                        Group::Arm(a) if self.initializers[a as usize].is_empty() => {
                            Some(p.arms[a as usize].region.0)
                        }
                        _ => None,
                    };
                    let declaration = *id;
                    let mut last_expr: Option<(exact_plan::Code, Option<Value>)> = None;
                    let mut node =
                        self.nodes
                            .evaluate(*id, path.clone(), |field, (id, body)| {
                                let expr = p.binding(*id).expr;
                                let value = if !field.unsets_on_refusal()
                                    && last_expr.as_ref().is_some_and(|(e, _)| *e == expr)
                                {
                                    Ok(last_expr.as_ref().unwrap().1.clone())
                                } else if field.unsets_on_refusal() {
                                    super::text(body, p, scope, budget)
                                } else {
                                    // The row caches the field as it is published: its
                                    // NaNs are the one NaN (LLP 1190 C10).
                                    let watch = watch
                                        .filter(|_| {
                                            matches!(field, Field::HostStyle(_) | Field::Style(..))
                                        })
                                        .and_then(|r| hook.as_deref_mut()?.row_style(r))
                                        .filter(|_| scope.reads().is_some_and(|r| r.is_empty()));
                                    run(body, p, scope).and_then(|v| {
                                        budget.charge(v.text_len(), body)?;
                                        let v = exact_core_eval::one_nan(v);
                                        if let Some(slot) = watch {
                                            RowStyle::capture(slot, scope, declaration, *id, &v);
                                        }
                                        let v = Some(v);
                                        last_expr = Some((expr, v.clone()));
                                        Ok(v)
                                    })
                                };
                                value
                                    .and_then(|value| {
                                        if let (Some(keep), Some(value)) =
                                            (hook.as_deref_mut(), &value)
                                        {
                                            keep.charge_outer(p, value.text_len())?;
                                        }
                                        Ok(value)
                                    })
                                    .map_err(|e| e.at(ReadSite::Binding(*id)))
                            })?;
                    let sole = hook.as_deref_mut().and_then(|h| {
                        let region = self.sole(Group::Node(*id))?;
                        h.keeps(p, region, slots.call.is_some())
                            .then_some((region, h))
                    });
                    match sole {
                        Some((region, sole)) => {
                            let site = slots.site(region, path, context);
                            let (children, bytes) =
                                sole.render(self, site, p, scope, writes, live)?;
                            budget
                                .charge(bytes, &[])
                                .map_err(|e| e.at(ReadSite::Region(region)))?;
                            node.children = children;
                        }
                        None => self.append(
                            Group::Node(*id),
                            &path,
                            p,
                            scope,
                            context,
                            previous,
                            writes,
                            live,
                            &mut node.children,
                            budget,
                            hook,
                            slots,
                        )?,
                    }
                    rows.push(node);
                }
                Site::Branch(i) => self.regions[*i as usize]
                    .visit(
                        p,
                        scope,
                        *i,
                        budget,
                        hook,
                        |branch, key, frame, budget, hook| {
                            let at = Arm {
                                region: *i,
                                branch,
                                path: &path,
                                key: &key,
                            };
                            self.arm(
                                at, p, frame, context, previous, writes, live, rows, budget, hook,
                                slots,
                            )
                        },
                    )
                    .map_err(|e| e.at(ReadSite::Region(*i)))?,
                Site::Use(id) => {
                    let mut call = self.enter_component(
                        p,
                        (*id, &path, slots),
                        CallerScope {
                            context,
                            base: scope,
                            track_owned: hook.as_deref().is_some_and(Sole::tracks_owned),
                        },
                        previous,
                        writes,
                        live,
                    )?;
                    let child = call.frame.context.clone();
                    self.append(
                        call.body,
                        &call.path,
                        p,
                        &mut call.frame,
                        &child,
                        previous,
                        writes,
                        live,
                        rows,
                        budget,
                        hook,
                        ScopePath::enter(&call.link),
                    )?;
                }
                Site::Slot(slot_idx) => {
                    let sl = &p.component_slots[*slot_idx as usize];
                    if let Some((context, fill_arm, caller_path)) =
                        slots.fill(sl.def.0, hook.as_deref())
                    {
                        let slot_path = address(&path, &format!("s{slot_idx}"));
                        let mut caller = CallerScope {
                            context,
                            base: scope,
                            track_owned: hook.as_deref().is_some_and(Sole::tracks_owned),
                        };
                        self.append(
                            Group::Arm(fill_arm),
                            &slot_path,
                            p,
                            &mut caller,
                            context,
                            previous,
                            writes,
                            live,
                            rows,
                            budget,
                            hook,
                            caller_path,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn is_literal_code(code: &[u8]) -> bool {
    let mut r = exact_plan::bytes::Reader::new(code);
    let Ok((op, _)) = exact_core_eval::instruction(&mut r) else {
        return false;
    };
    if !matches!(
        op,
        Opcode::Number | Opcode::Str | Opcode::Bool | Opcode::Unit | Opcode::None
    ) {
        return false;
    }
    matches!(
        exact_core_eval::instruction(&mut r),
        Ok((Opcode::Return, _))
    )
}

/// The panel link's render through a gate; generic, so only a product with the link holds it.
#[path = "gated.rs"]
pub mod gated;

pub mod delivered;

#[cfg(test)]
mod tests {
    /// Seed: an address or a count written any other way than the formatter writes it
    /// names another frame.
    #[test]
    fn an_address_is_written_as_the_formatter_writes_it() {
        for (path, key) in [
            ("", ""),
            ("/0", "n:1"),
            ("/0:3:n:7/1", "s:a key of more than nine bytes"),
        ] {
            let formatted = format!("{path}:{}:{key}", key.len());
            assert_eq!(super::address(path, key), formatted);
        }
        for n in [0, 9, 10, 99, 100, 12_345, usize::MAX] {
            let mut written = String::new();
            super::push_decimal(&mut written, n);
            assert_eq!(written, n.to_string());
        }
    }
}
