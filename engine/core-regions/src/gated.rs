//! Ordinary and panel renders share the same forest walk. Only the panel
//! link supplies a gate that can defer children until selection (LLP 1190 C4).
use super::{
    address, push_decimal, CallerScope, Enclosing, Forest, Hook, Keyed, Link, Rendered, RowStyle,
    ScopePath, Sole,
};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{Budget, Item};
use alloc::borrow::Cow;
use exact_core::keyed::instances::{Context, Instances, LocalWrites};
use exact_core::keyed::schedule::{Group, Site};
use exact_core::keyed::tree::Node;
use exact_core::scene_delta::Field;
use exact_core_eval::{run, ReadSite, Scope, Trap};
use exact_plan::{NodesId, Plan, Value};

/// How a node stands at a gate.
#[derive(Clone, Copy, PartialEq)]
pub enum Stand {
    /// No node of the gate's.
    Free,
    /// The gate's node, its children rendered.
    Open,
    /// The gate's node, its children held back.
    Held,
}

/// Whether a node's children render where it stands.
pub trait Gate {
    /// Ordinary rows can reuse a stored expression across adjacent fields.
    /// Panel renders account for each field separately.
    fn reuse_fields(&self) -> bool {
        false
    }

    /// How the node declared `id` stands at `path`.
    fn holds(
        &mut self,
        id: u32,
        path: &str,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        live: &mut Instances<Value>,
    ) -> Stand;
}

pub(super) struct Ungated;
impl Gate for Ungated {
    fn reuse_fields(&self) -> bool {
        true
    }

    fn holds(
        &mut self,
        _: u32,
        _: &str,
        _: &Instances<Value>,
        _: &LocalWrites<Value>,
        _: &mut Instances<Value>,
    ) -> Stand {
        Stand::Free
    }
}

/// Where a branch renders: its region, which arm, the path of its site and its key.
#[derive(Clone, Copy)]
struct Arm<'a> {
    region: u32,
    branch: usize,
    path: &'a str,
    key: &'a str,
}

struct Walk<'a, G> {
    forest: &'a Forest,
    p: &'a Plan,
    previous: &'a Instances<Value>,
    writes: &'a LocalWrites<Value>,
    gate: &'a mut G,
    inside_panel: bool,
}

/// A whole render, as [`Forest::render`], through `gate`.
pub fn render<G: Gate>(
    forest: &Forest,
    p: &Plan,
    scope: &mut dyn Scope,
    previous: &Instances<Value>,
    writes: &LocalWrites<Value>,
    gate: &mut G,
    hook: &mut Hook<'_>,
) -> Result<(Vec<Node<Value>>, Instances<Value>), Trap> {
    let mut walk = Walk {
        forest,
        p,
        previous,
        writes,
        gate,
        inside_panel: false,
    };
    let (mut live, mut rows) = (Instances::default(), Vec::new());
    walk.append(
        (forest.tree.root, Cow::Borrowed("")),
        scope,
        &Context::default(),
        &mut live,
        &mut rows,
        &mut Budget(0),
        hook,
        ScopePath::default(),
    )?;
    Ok((rows, live))
}

/// One occurrence of the keyed region `region`, as [`Forest::occurrence`] renders it,
/// through `gate`. A nested row renders with the panel or component it belongs to.
#[allow(clippy::too_many_arguments)]
pub fn occurrence<G: Gate>(
    forest: &Forest,
    (region, path): (u32, &str),
    context: &Context<Value>,
    p: &Plan,
    scope: &mut dyn Scope,
    (previous, writes): (&Instances<Value>, &LocalWrites<Value>),
    live: &mut Instances<Value>,
    (keyed, index): (&Keyed, usize),
    gate: &mut G,
    hook: &mut Hook<'_>,
) -> Result<Rendered, Trap> {
    let mut walk = Walk {
        forest,
        p,
        previous,
        writes,
        gate,
        inside_panel: false,
    };
    let earlier = scope.reads().map(core::mem::take);
    let mut frame = Item {
        context: context.clone(),
        ..Item::row(scope, Some(region), &keyed.item, index)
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
        walk.arm(
            at,
            &mut frame,
            context,
            live,
            &mut rows,
            &mut budget,
            hook,
            ScopePath::default(),
        )
    })();
    let reads = crate::finish_reads(scope, earlier);
    result.map_err(|e| e.at(ReadSite::Region(region)))?;
    Ok(Rendered {
        nodes: rows,
        reads,
        bytes: budget.0 + keyed.bytes,
    })
}

impl<G: Gate> Walk<'_, G> {
    /// One branch of a region at `path`, keyed `key`, in its frame: the arm's state and
    /// its nodes, appended to `rows`.
    #[allow(clippy::too_many_arguments)]
    fn arm(
        &mut self,
        at: Arm<'_>,
        frame: &mut Item<'_>,
        context: &Context<Value>,
        live: &mut Instances<Value>,
        rows: &mut Vec<Node<Value>>,
        budget: &mut Budget,
        hook: &mut Hook<'_>,
        slots: ScopePath<'_>,
    ) -> Result<(), Trap> {
        let (forest, p) = (self.forest, self.p);
        frame.track_owned = hook.as_deref().is_some_and(Sole::tracks_owned);
        let i = at.region as usize;
        let Some(arm) = p.regions[i].arms.iter().nth(at.branch) else {
            return Ok(());
        };
        let prefix = address(at.path, at.key);
        budget.charge(
            prefix.len(),
            &forest.programs.steps(forest.regions[i].subject, p)?,
        )?;
        if let Some(keep) = hook.as_deref_mut() {
            keep.charge_outer(p, prefix.len())?;
        }
        frame.context = if forest.scoped(arm.0 as usize) {
            live.enter_in(
                self.previous,
                self.writes,
                context,
                prefix.clone(),
                frame.value.cloned(),
                frame.index,
                Some(at.region),
                || forest.initialize_arm(arm.0, p, frame),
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
            (Group::Arm(arm.0), Cow::Owned(prefix)),
            frame,
            &context,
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

    fn node(
        &self,
        at: Group,
        declaration: u32,
        path: String,
        scope: &mut dyn Scope,
        budget: &mut Budget,
        hook: &mut Hook<'_>,
    ) -> Result<Node<Value>, Trap> {
        let (forest, p) = (self.forest, self.p);
        let reuse = self.gate.reuse_fields();
        let watch = match at {
            Group::Arm(a) if reuse && forest.initializers(a).next().is_none() => {
                Some(p.arms[a as usize].region.0)
            }
            _ => None,
        };
        let mut last_expr: Option<(exact_plan::Code, Value)> = None;
        forest
            .nodes
            .evaluate(declaration, path, |field, (id, body)| {
                let steps = forest.programs.steps(*body, p)?;
                let mut evaluate = || {
                    if field.unsets_on_refusal() {
                        return crate::text(&steps, p, scope, budget);
                    }
                    let expr = reuse.then(|| p.binding(*id).expr);
                    if let Some((_, cached)) = last_expr.as_ref().filter(|(e, _)| Some(*e) == expr)
                    {
                        return Ok(Some(cached.clone()));
                    }
                    let style = watch
                        .filter(|_| matches!(field, Field::HostStyle(_) | Field::Style(..)))
                        .and_then(|r| hook.as_deref_mut()?.row_style(r))
                        .filter(|_| scope.reads().is_some_and(|r| r.is_empty()));
                    let value = run(&steps, p, scope)?;
                    budget.charge(value.text_len(), &steps)?;
                    let value = exact_core_eval::one_nan(value);
                    if let Some(slot) = style {
                        RowStyle::capture(slot, scope, declaration, *id, &value);
                    }
                    last_expr = expr.map(|e| (e, value.clone()));
                    Ok(Some(value))
                };
                evaluate()
                    .and_then(|value| {
                        if let (Some(keep), Some(v)) = (hook.as_deref_mut(), &value) {
                            keep.charge_outer(p, v.text_len())?;
                        }
                        Ok(value)
                    })
                    .map_err(|e| e.at(ReadSite::Binding(*id)))
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn append(
        &mut self,
        (at, mut prefix): (Group, Cow<'_, str>),
        scope: &mut dyn Scope,
        context: &Context<Value>,
        live: &mut Instances<Value>,
        rows: &mut Vec<Node<Value>>,
        budget: &mut Budget,
        hook: &mut Hook<'_>,
        slots: ScopePath<'_>,
    ) -> Result<(), Trap> {
        let (forest, p) = (self.forest, self.p);
        let (previous, writes) = (self.previous, self.writes);
        let children = forest.tree.children(at);
        let split = !children.is_empty() && scope.siblings().is_some();
        for (position, (_, site)) in children.iter().enumerate() {
            // Only the final sibling can extend the arm address in place.
            let mut path = match &mut prefix {
                Cow::Owned(s) if position + 1 == children.len() => core::mem::take(s),
                s => {
                    let mut path = String::with_capacity(s.len() + 4);
                    path.push_str(s);
                    path
                }
            };
            path.push('/');
            push_decimal(&mut path, position);
            if split && budget.reuse(scope, position, &path, rows.len(), hook) {
                continue;
            }
            match site {
                Site::Node(id) => {
                    if !p.node(NodesId(*id)).handlers.is_empty() {
                        live.bind(path.clone(), *id, context);
                    }
                    budget.charge(path.len(), &[])?;
                    if let Some(keep) = hook.as_deref_mut() {
                        keep.charge_outer(p, path.len())?;
                    }
                    let mut node = self.node(at, *id, path, scope, budget, hook)?;
                    let stand = self.gate.holds(*id, &node.row.key, previous, writes, live);
                    let needs_parent =
                        slots.call.is_some() || stand != Stand::Free || self.inside_panel;
                    let group = Group::Node(*id);
                    let sole = hook
                        .as_deref_mut()
                        .and_then(|keep| forest.sole(group).map(|region| (region, keep)));
                    match sole {
                        _ if stand == Stand::Held => {}
                        Some((region, keep)) if keep.keeps(p, region, needs_parent) => {
                            let site = slots.site(region, node.row.key.clone(), context);
                            let (children, bytes) =
                                keep.render(forest, site, p, scope, writes, live)?;
                            budget
                                .charge(bytes, &[])
                                .map_err(|e| e.at(ReadSite::Region(region)))?;
                            node.children = children;
                        }
                        _ => {
                            let inside = self.inside_panel;
                            self.inside_panel |= stand == Stand::Open;
                            self.append(
                                (group, Cow::Borrowed(&node.row.key)),
                                scope,
                                context,
                                live,
                                &mut node.children,
                                budget,
                                hook,
                                slots,
                            )?;
                            self.inside_panel = inside;
                        }
                    }
                    rows.push(node);
                }
                Site::Branch(i) => forest
                    .region(*i, p)?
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
                            self.arm(at, frame, context, live, rows, budget, hook, slots)
                        },
                    )
                    .map_err(|e| e.at(ReadSite::Region(*i)))?,
                Site::Use(id) => {
                    let mut call = forest.enter_component(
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
                        (call.body, Cow::Borrowed(&call.path)),
                        &mut call.frame,
                        &child,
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
                            (Group::Arm(fill_arm), Cow::Owned(slot_path)),
                            &mut caller,
                            context,
                            live,
                            rows,
                            budget,
                            hook,
                            caller_path,
                        )?;
                    }
                }
            }
            if split {
                budget.finish(scope, position, rows.len(), hook);
            }
        }
        Ok(())
    }
}
