//! Static component and action effect footprints (`LLP 1196` D3a).
//!
//! Computes `EffectFootprint` directly on Contract's checking representation
//! (`File` + `Expanded`) so `only writes` / `writes none` frame properties
//! discharge in `O(footprint)` (`Validation::frame`) and isolated component
//! properties qualify for sound component-local verification without building
//! a second component IR.

use contract_syntax::{Action, Component, Expanded, Expr, File, Node, PropertyKind, Stmt};
use std::collections::{BTreeMap, BTreeSet};

const NAV_VERBS: &[&str] = &["go", "push", "pop", "back", "open", "replace", "select"];
const FOCUS_COMMANDS: &[&str] = &[
    "focus",
    "blur",
    "showModal",
    "closeModal",
    "openPopover",
    "closePopover",
];

/// Static effect footprint for a component or the expanded root (`LLP 1196` D3a).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EffectFootprint {
    /// State and mutation slots owned by this component.
    pub owned_slots: BTreeSet<String>,
    /// Shared slots (outside `owned_slots`) read by derives, actions, or view.
    pub read_shared: BTreeSet<String>,
    /// Shared slots (outside `owned_slots`) written by actions or continuations.
    pub write_shared: BTreeSet<String>,
    /// External HTTP/data sources referenced by resources or `send`.
    pub sources: BTreeSet<String>,
    /// Mutations declared or sent by this component.
    pub mutations: BTreeSet<String>,
    /// Navigation verbs (`go`, `push`, `back`, `select`, …) called by actions.
    pub nav_verbs: BTreeSet<String>,
    /// Host/module commands and capabilities invoked by actions.
    pub capabilities: BTreeSet<String>,
    /// True if any action invokes focus/modal/popover commands or touches focus state.
    pub touches_focus: bool,
    /// True if any written slot is read by view layout, visibility, text, or list nodes.
    pub touches_layout_visible: bool,
    /// True if the component declares timers/tasks or arms scheduled continuations.
    pub arms_timer: bool,
    /// True if any derive, resource, or action reads `performanceNow()` or `exactTime()`.
    pub reads_clock: bool,
    /// True if any action sends a queued mutation or uses a shared command queue.
    pub uses_shared_queue: bool,
}

impl EffectFootprint {
    /// True when the component neither reads nor writes shared state outside its own slots.
    pub fn is_isolated(&self) -> bool {
        self.read_shared.is_empty() && self.write_shared.is_empty()
    }
}

/// Static transitive write footprint for one action or for `after clock`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActionFootprint {
    /// Transitive slot writes mapped to one concrete witness call chain
    /// (for example `["clock", "task poll", "helper", "write userSlot"]`).
    pub writes: BTreeMap<String, Vec<String>>,
    /// Host/module commands called transitively.
    pub capabilities: BTreeSet<String>,
    /// Navigation verbs used transitively.
    pub nav_verbs: BTreeSet<String>,
    /// Non-empty when a recursive call/send cycle or unresolved write prevents
    /// bounding the write set statically.
    pub unresolved: Vec<String>,
    /// Number of AST nodes/edges visited while computing this footprint (W10 check).
    pub visited: usize,
}

/// Result of checking an `only writes <slots>` / `writes none` frame property
/// against static footprints (`LLP 1196` D3a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameVerdict {
    /// Every statically reachable write belongs to the declared allowlist (`Evidence::Checked`).
    Checked {
        /// Static write set proven subset of allowed slots.
        writes: BTreeSet<String>,
        /// Footprint work visited.
        visited: usize,
    },
    /// Static footprint found a potential write outside the allowlist or an unresolved cycle.
    /// Reported as `Unknown` (never `False` without a replayed counterexample).
    Unknown {
        /// Offending slot name (if concrete).
        offending_slot: Option<String>,
        /// Witness call chain to the offending write.
        call_chain: Vec<String>,
        /// Human-readable reason.
        reason: String,
    },
}

/// Component-local verification qualification result (`LLP 1196` D3a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Locality {
    /// Property read cone lies strictly inside one isolated component's owned slots.
    ComponentLocal {
        /// Component name.
        component: String,
    },
    /// Property spans multiple components or shared state; requires whole-program product check.
    WholeProgram {
        /// Why component-local reduction is disabled.
        reason: String,
    },
}

/// Complete footprint table for a Contract program.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProgramFootprints {
    /// Per-component footprints keyed by authored component name.
    pub components: BTreeMap<String, EffectFootprint>,
    /// Expanded root footprint.
    pub root: EffectFootprint,
    /// Transitive footprints for every action on the expanded root.
    pub actions: BTreeMap<String, ActionFootprint>,
    /// Transitive footprint for `after clock` (tasks, mutation `then` continuations, queued drains).
    pub clock: ActionFootprint,
}

/// Compute static footprints for all authored components and the expanded root.
pub fn compute_footprints(file: &File, expanded: &Expanded) -> ProgramFootprints {
    let mut components = BTreeMap::new();
    for comp in &file.components {
        components.insert(comp.name.clone(), component_footprint(comp));
    }

    let root = component_footprint(&expanded.root);
    let mut actions = BTreeMap::new();
    for action in &expanded.root.actions {
        actions.insert(
            action.name.clone(),
            action_footprint(&expanded.root, action),
        );
    }
    let clock = clock_footprint(&expanded.root);

    ProgramFootprints {
        components,
        root,
        actions,
        clock,
    }
}

/// Check an `only writes <allowed>` (or `writes none` when empty) frame property
/// in `O(footprint)` time.
pub fn check_only_writes(
    footprints: &ProgramFootprints,
    kind: &PropertyKind,
    allowed: &[String],
) -> FrameVerdict {
    let allow: BTreeSet<&str> = allowed.iter().map(String::as_str).collect();
    let fp = match kind {
        PropertyKind::After(action) => match footprints.actions.get(action) {
            Some(fp) => fp,
            None => {
                return FrameVerdict::Unknown {
                    offending_slot: None,
                    call_chain: vec![action.clone()],
                    reason: format!("unknown action `{action}` in frame check"),
                }
            }
        },
        PropertyKind::Clock => &footprints.clock,
        _ => {
            return FrameVerdict::Unknown {
                offending_slot: None,
                call_chain: Vec::new(),
                reason: "`only writes` requires `after <action>` or `after clock`".into(),
            }
        }
    };
    if let Some(reason) = fp.unresolved.first() {
        return FrameVerdict::Unknown {
            offending_slot: None,
            call_chain: Vec::new(),
            reason: reason.clone(),
        };
    }
    for (slot, chain) in &fp.writes {
        if !allow.contains(slot.as_str()) {
            return FrameVerdict::Unknown {
                offending_slot: Some(slot.clone()),
                call_chain: chain.clone(),
                reason: format!(
                    "static footprint writes `{slot}` outside allowlist via {}",
                    chain.join(" -> ")
                ),
            };
        }
    }
    FrameVerdict::Checked {
        writes: fp.writes.keys().cloned().collect(),
        visited: fp.visited,
    }
}

/// Determine whether a property reading `read_slots` qualifies for sound component-local
/// verification (`Exhaustive (component-local)`) or requires whole-program exploration.
pub fn check_locality(footprints: &ProgramFootprints, read_slots: &BTreeSet<String>) -> Locality {
    if read_slots.is_empty() {
        return Locality::WholeProgram {
            reason: "property reads no component-owned slot".into(),
        };
    }
    let mut matching: Vec<&str> = Vec::new();
    for (name, fp) in &footprints.components {
        if read_slots.is_subset(&fp.owned_slots) && fp.is_isolated() {
            matching.push(name.as_str());
        }
    }
    if matching.len() == 1 {
        Locality::ComponentLocal {
            component: matching[0].to_string(),
        }
    } else if matching.is_empty() {
        Locality::WholeProgram {
            reason: format!(
                "property read cone {:?} spans multiple components or shared state",
                read_slots
            ),
        }
    } else {
        Locality::WholeProgram {
            reason: format!(
                "multiple isolated components match slot names {:?}",
                matching
            ),
        }
    }
}

/// Collect bare identifier names read by an expression (closing over `old(...)` and derives).
pub fn expr_read_slots(root: &Component, expr: &Expr) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut seen_derives = BTreeSet::new();
    collect_expr_reads(root, expr, &BTreeSet::new(), &mut seen_derives, &mut out);
    out
}

fn collect_expr_reads(
    root: &Component,
    expr: &Expr,
    bound: &BTreeSet<String>,
    seen_derives: &mut BTreeSet<String>,
    out: &mut BTreeSet<String>,
) {
    match expr {
        Expr::Ident(name, _) if !bound.contains(name) => {
            if root.states.iter().any(|s| s.name == *name)
                || root.mutations.iter().any(|m| m.name == *name)
            {
                out.insert(name.clone());
            } else if seen_derives.insert(name.clone()) {
                if let Some(d) = root.derives.iter().find(|d| d.name == *name) {
                    collect_expr_reads(root, &d.expr, &BTreeSet::new(), seen_derives, out);
                }
            }
        }
        _ => {
            for (child, binds) in expr.scoped_operands() {
                if binds.is_empty() {
                    collect_expr_reads(root, child, bound, seen_derives, out);
                } else {
                    let mut next = bound.clone();
                    next.extend(binds.iter().map(String::from));
                    collect_expr_reads(root, child, &next, seen_derives, out);
                }
            }
        }
    }
}

fn component_footprint(c: &Component) -> EffectFootprint {
    let mut fp = EffectFootprint::default();
    for s in &c.states {
        fp.owned_slots.insert(s.name.clone());
    }
    for m in &c.mutations {
        fp.owned_slots.insert(m.name.clone());
        fp.mutations.insert(m.name.clone());
        if m.mode == contract_syntax::MutationMode::Queue {
            fp.uses_shared_queue = true;
        }
    }
    for r in &c.resources {
        fp.sources.insert(r.source.clone());
        if r.source == "exactTime" {
            fp.reads_clock = true;
        }
    }
    if !c.tasks.is_empty() {
        fp.arms_timer = true;
    }

    let mut view_reads = BTreeSet::new();
    let mut seen_derives = BTreeSet::new();
    for node in Node::walk(&c.view) {
        for expr in node_exprs(node) {
            scan_expr_effects(c, expr, &mut fp, &mut view_reads, &mut seen_derives);
        }
    }
    for d in &c.derives {
        let mut dummy = BTreeSet::new();
        scan_expr_effects(c, &d.expr, &mut fp, &mut dummy, &mut seen_derives);
    }

    let mut written_any = BTreeSet::new();
    for action in &c.actions {
        let afp = action_footprint(c, action);
        for slot in afp.writes.keys() {
            written_any.insert(slot.clone());
            if !fp.owned_slots.contains(slot) {
                fp.write_shared.insert(slot.clone());
            }
        }
        for cap in &afp.capabilities {
            if FOCUS_COMMANDS.contains(&cap.as_str()) {
                fp.touches_focus = true;
            }
            fp.capabilities.insert(cap.clone());
        }
        fp.nav_verbs.extend(afp.nav_verbs);
        scan_stmt_reads_and_sources(c, &action.body, &mut fp, &mut seen_derives);
    }

    if written_any.iter().any(|s| view_reads.contains(s)) {
        fp.touches_layout_visible = true;
    }
    fp
}

fn node_exprs(node: &Node) -> Vec<&Expr> {
    let mut out = Vec::new();
    match node {
        Node::Element {
            positional, attrs, ..
        } => {
            for p in positional {
                out.push(p);
            }
            for a in attrs {
                out.push(&a.value);
            }
        }
        Node::Use { args, .. } => {
            for a in args {
                out.push(&a.value);
            }
        }
        Node::When { cond, .. } => out.push(cond),
        Node::Each { list, key, .. } => {
            out.push(list);
            out.push(key);
        }
        Node::Match { subject, .. } => out.push(subject),
        Node::MatchArms {
            subject, outcome, ..
        } => {
            out.push(subject);
            if let Some(o) = outcome {
                if let Some(g) = &o.gate {
                    out.push(g);
                }
            }
        }
        Node::Let { value, .. } => out.push(value),
        Node::WithStyle { attrs, .. } => {
            for a in attrs {
                out.push(&a.value);
            }
        }
        Node::Section { attrs, when, .. } => {
            for a in attrs {
                out.push(&a.value);
            }
            if let Some(w) = when {
                out.push(w);
            }
        }
        Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
    }
    out
}

fn scan_expr_effects(
    c: &Component,
    expr: &Expr,
    fp: &mut EffectFootprint,
    reads: &mut BTreeSet<String>,
    seen_derives: &mut BTreeSet<String>,
) {
    match expr {
        Expr::Ident(name, _) => {
            if fp.owned_slots.contains(name) {
                reads.insert(name.clone());
            } else if c.props.iter().any(|p| p.name == *name)
                || c.injects.iter().any(|p| p.name == *name)
            {
                fp.read_shared.insert(name.clone());
            } else if seen_derives.insert(name.clone()) {
                if let Some(d) = c.derives.iter().find(|d| d.name == *name) {
                    scan_expr_effects(c, &d.expr, fp, reads, seen_derives);
                }
            }
        }
        Expr::Call(name, args, _) => {
            if name == "performanceNow" || name == "exactTime" {
                fp.reads_clock = true;
            }
            if NAV_VERBS.contains(&name.as_str()) {
                fp.nav_verbs.insert(name.clone());
            }
            for a in args {
                scan_expr_effects(c, a, fp, reads, seen_derives);
            }
        }
        _ => {
            for child in expr.operands() {
                scan_expr_effects(c, child, fp, reads, seen_derives);
            }
        }
    }
}

fn scan_stmt_reads_and_sources(
    c: &Component,
    stmts: &[Stmt],
    fp: &mut EffectFootprint,
    seen_derives: &mut BTreeSet<String>,
) {
    let mut dummy = BTreeSet::new();
    for s in stmts {
        match s {
            Stmt::Assign { expr, .. } | Stmt::Let { expr, .. } => {
                scan_expr_effects(c, expr, fp, &mut dummy, seen_derives);
            }
            Stmt::Send {
                target,
                source,
                args,
                ..
            } => {
                fp.mutations.insert(target.clone());
                fp.sources.insert(source.clone());
                for a in args {
                    scan_expr_effects(c, a, fp, &mut dummy, seen_derives);
                }
            }
            Stmt::Command { name, args, .. } => {
                if FOCUS_COMMANDS.contains(&name.as_str()) {
                    fp.touches_focus = true;
                }
                for a in args {
                    scan_expr_effects(c, a, fp, &mut dummy, seen_derives);
                }
            }
            Stmt::Call { args, body, .. } => {
                for a in args {
                    scan_expr_effects(c, a, fp, &mut dummy, seen_derives);
                }
                scan_stmt_reads_and_sources(c, body, fp, seen_derives);
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                scan_expr_effects(c, cond, fp, &mut dummy, seen_derives);
                scan_stmt_reads_and_sources(c, then, fp, seen_derives);
                scan_stmt_reads_and_sources(c, otherwise, fp, seen_derives);
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                scan_expr_effects(c, subject, fp, &mut dummy, seen_derives);
                scan_stmt_reads_and_sources(c, &some.1, fp, seen_derives);
                scan_stmt_reads_and_sources(c, none, fp, seen_derives);
            }
            Stmt::MatchArms {
                subject,
                outcome,
                arms,
                ..
            } => {
                scan_expr_effects(c, subject, fp, &mut dummy, seen_derives);
                if let Some(o) = outcome {
                    if let Some(g) = &o.gate {
                        scan_expr_effects(c, g, fp, &mut dummy, seen_derives);
                    }
                }
                for arm in arms {
                    scan_stmt_reads_and_sources(c, &arm.body, fp, seen_derives);
                }
            }
            Stmt::Refresh { .. } | Stmt::More { .. } | Stmt::Retry { .. } => {}
        }
    }
}

fn action_footprint(root: &Component, action: &Action) -> ActionFootprint {
    let mut out = ActionFootprint::default();
    let mut active = BTreeSet::new();
    let mut chain = vec![action.name.clone()];
    walk_action(root, action, &mut active, &mut chain, &mut out);
    out
}

fn clock_footprint(root: &Component) -> ActionFootprint {
    let mut out = ActionFootprint::default();
    let mut active = BTreeSet::new();
    for task in &root.tasks {
        let target = &task.timer.1;
        let mut chain = vec![
            "clock".into(),
            format!("task {}", task.name),
            target.clone(),
        ];
        if let Some(act) = root.actions.iter().find(|a| a.name == *target) {
            walk_action(root, act, &mut active, &mut chain, &mut out);
        }
    }
    for sequence in &root.sequences {
        if let Some((ended, _)) = &sequence.ended {
            let mut chain = vec![
                "clock".into(),
                format!("sequence {} ended", sequence.name),
                ended.clone(),
            ];
            if let Some(act) = root.actions.iter().find(|a| a.name == *ended) {
                walk_action(root, act, &mut active, &mut chain, &mut out);
            }
        }
    }
    for m in &root.mutations {
        if m.mode == contract_syntax::MutationMode::Queue {
            out.writes
                .entry(m.name.clone())
                .or_insert_with(|| vec!["clock".into(), format!("queue drain {}", m.name)]);
        }
        for (then_name, _) in m.continuations() {
            let mut chain = vec![
                "clock".into(),
                format!("mutation {} then", m.name),
                then_name.clone(),
            ];
            if let Some(act) = root.actions.iter().find(|a| a.name == *then_name) {
                walk_action(root, act, &mut active, &mut chain, &mut out);
            }
        }
    }
    out
}

fn walk_action(
    root: &Component,
    action: &Action,
    active: &mut BTreeSet<String>,
    chain: &mut Vec<String>,
    out: &mut ActionFootprint,
) {
    if !active.insert(action.name.clone()) {
        out.unresolved.push(format!(
            "call/send cycle through `{}` via {}",
            action.name,
            chain.join(" -> ")
        ));
        return;
    }
    walk_stmts(root, &action.body, active, chain, out);
    active.remove(&action.name);
}

fn walk_stmts(
    root: &Component,
    stmts: &[Stmt],
    active: &mut BTreeSet<String>,
    chain: &mut Vec<String>,
    out: &mut ActionFootprint,
) {
    for stmt in stmts {
        out.visited += 1;
        match stmt {
            Stmt::Assign { target, expr, .. } => {
                record_nav_verbs(expr, &mut out.nav_verbs);
                out.writes.entry(target.clone()).or_insert_with(|| {
                    let mut c = chain.clone();
                    c.push(format!("write {target}"));
                    c
                });
            }
            Stmt::Send { target, .. } => {
                out.writes.entry(target.clone()).or_insert_with(|| {
                    let mut c = chain.clone();
                    c.push(format!("send {target}"));
                    c
                });
                if let Some(m) = root.mutations.iter().find(|m| m.name == *target) {
                    for (then_name, _) in m.continuations() {
                        if let Some(act) = root.actions.iter().find(|a| a.name == *then_name) {
                            chain.push(format!("then {then_name}"));
                            walk_action(root, act, active, chain, out);
                            chain.pop();
                        }
                    }
                }
            }
            Stmt::Command { name, .. } => {
                if let Some(callee) = root.actions.iter().find(|a| a.name == *name) {
                    chain.push(name.clone());
                    walk_action(root, callee, active, chain, out);
                    chain.pop();
                } else {
                    out.capabilities.insert(name.clone());
                }
            }
            Stmt::Call { action, body, .. } => {
                chain.push(action.clone());
                if !body.is_empty() {
                    walk_stmts(root, body, active, chain, out);
                } else if let Some(callee) = root.actions.iter().find(|a| a.name == *action) {
                    walk_action(root, callee, active, chain, out);
                }
                chain.pop();
            }
            Stmt::If {
                then, otherwise, ..
            } => {
                walk_stmts(root, then, active, chain, out);
                walk_stmts(root, otherwise, active, chain, out);
            }
            Stmt::Match { some, none, .. } => {
                walk_stmts(root, &some.1, active, chain, out);
                walk_stmts(root, none, active, chain, out);
            }
            Stmt::MatchArms { arms, .. } => {
                for arm in arms {
                    walk_stmts(root, &arm.body, active, chain, out);
                }
            }
            Stmt::Let { .. } | Stmt::Refresh { .. } | Stmt::More { .. } | Stmt::Retry { .. } => {}
        }
    }
}

fn record_nav_verbs(expr: &Expr, nav_verbs: &mut BTreeSet<String>) {
    if let Expr::Call(name, args, _) = expr {
        if NAV_VERBS.contains(&name.as_str()) {
            nav_verbs.insert(name.clone());
        }
        for a in args {
            record_nav_verbs(a, nav_verbs);
        }
        return;
    }
    for child in expr.operands() {
        record_nav_verbs(child, nav_verbs);
    }
}
