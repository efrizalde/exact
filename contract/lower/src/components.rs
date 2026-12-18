//! Compiled-once component lowering (LLP 1191 S4a, LLP 1243.002 D4).
//!
//! Admission and selective site retention live in [`crate::components_admit`]; this module
//! declares `component_defs`, lowers their bodies under component-local name tables, and
//! emits `component_uses` and `component_slots` rows.

use crate::{err, LowerError, Lowerer};
use contract_syntax::{Attr, Component, Expr, Node, Span};
use exact_plan::{
    ActionsId, ActionsRange, ArgsRange, ArmsId, ComponentDefsId, ComponentSlotsRow,
    ComponentUsesRow, DerivesId, DerivesRange, NodesId, RegionKind, SlotsId, SlotsRange, TypesId,
    Value,
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
pub(crate) use crate::components_admit::{prepare, AdmissionWork};
pub(crate) use crate::components_admit::{prepare_with_expanded_tier, Prepared};

/// Context key distinguishing compiled-once lowering variants of one component
/// (`LLP 1243.002` D4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub(crate) struct ContextKey {
    pub(crate) popover_child: bool,
    pub(crate) a11y_merged: bool,
}

impl ContextKey {
    pub(crate) fn suffix(self) -> &'static str {
        match (self.popover_child, self.a11y_merged) {
            (false, false) => "",
            (true, false) => "$pop",
            (false, true) => "$a11y",
            (true, true) => "$pop$a11y",
        }
    }

    pub(crate) fn def_name(self, base: &str) -> String {
        format!("{base}{}", self.suffix())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CompiledDef<'a> {
    pub(crate) id: ComponentDefsId,
    pub(crate) ci: usize,
    pub(crate) arm: ArmsId,
    pub(crate) instance: u32,
    pub(crate) context: ContextKey,
    props: Vec<Option<DerivesId>>,
    /// Action-prop placeholder actions, aligned with `component.props` (`Some` only for `Ty::Action`).
    action_props: Vec<Option<ActionsId>>,
    /// Local state slots owned by `arm`.
    slots: Vec<SlotsId>,
    /// Local actions declared by this component (followed by `action_props` in `action_names`).
    local_actions: Vec<ActionsId>,
    /// Whether this def emitted a `component_def_frames` row or uses Slice-B features.
    framed: bool,
    derives: Vec<usize>,
    pub(crate) component: &'a Component,
}

/// The name tables an expression of one declaration compiles against.
pub(crate) struct Mappings<'a> {
    root: &'a Component,
    slots: Vec<SlotsId>,
    derives: Vec<DerivesId>,
    actions: Vec<ActionsId>,
    slot_names: std::collections::HashMap<&'a str, Result<usize, usize>>,
    action_names: std::collections::HashMap<&'a str, usize>,
    action_prop_types: BTreeMap<usize, usize>,
    active: (usize, Vec<Option<DerivesId>>, Option<u32>),
}

impl<'a> Mappings<'a> {
    fn new(root: &'a Component) -> Self {
        let active = (0, Vec::new(), None);
        Self {
            root,
            slots: Vec::new(),
            derives: Vec::new(),
            actions: Vec::new(),
            slot_names: std::collections::HashMap::new(),
            action_names: std::collections::HashMap::new(),
            action_prop_types: BTreeMap::new(),
            active,
        }
    }
}

#[derive(Default)]
pub(crate) struct Compiled<'a> {
    pub(crate) defs: BTreeMap<(String, ContextKey), CompiledDef<'a>>,
    pub(crate) site_contexts: BTreeMap<(String, Span), ContextKey>,
    pub(crate) active_component: usize,
    pub(crate) active_props: Vec<Option<DerivesId>>,
    pub(crate) active_action_prop_types: BTreeMap<usize, usize>,
    pub(crate) active_instance: Option<u32>,
    /// The declaration being lowered, `None` for the root: a queued choice compiles in it.
    pub(crate) active_def: Option<ComponentDefsId>,
    /// Each lowered declaration's name tables, for choices compiled after it.
    mappings: BTreeMap<u32, Mappings<'a>>,
}

fn expr_reads<'a>(value: &'a Expr, names: &mut BTreeSet<&'a str>, bound: &mut Vec<&'a str>) {
    if let Expr::Ident(name, _) = value {
        if !bound.contains(&name.as_str()) {
            names.insert(name);
        }
    }
    for (child, binds) in value.scoped_operands() {
        let start = bound.len();
        bound.extend(binds.iter());
        expr_reads(child, names, bound);
        bound.truncate(start);
    }
}

pub(crate) fn component_reads(component: &Component) -> (BTreeSet<&str>, Vec<usize>) {
    if component.props.is_empty() && component.derives.is_empty() {
        return Default::default();
    }
    fn view<'a>(nodes: &'a [Node], names: &mut BTreeSet<&'a str>, bound: &mut Vec<&'a str>) {
        for node in nodes {
            if let Node::Each { list, key, .. } = node {
                expr_reads(list, names, bound);
                let start = bound.len();
                if let Some((_, binds)) = node.scoped_child_lists().next() {
                    bound.extend(binds.iter());
                }
                expr_reads(key, names, bound);
                bound.truncate(start);
            } else if let Node::Element {
                positional, attrs, ..
            } = node
            {
                for value in positional.iter().chain(
                    attrs
                        .iter()
                        .flat_map(contract_syntax::inline::attribute_values),
                ) {
                    expr_reads(value, names, bound);
                }
            } else {
                for value in node.exprs() {
                    expr_reads(value, names, bound);
                }
            }
            for (children, binds) in node.scoped_child_lists() {
                let start = bound.len();
                bound.extend(binds.iter());
                view(children, names, bound);
                bound.truncate(start);
            }
        }
    }
    let (mut names, mut bound) = (BTreeSet::new(), Vec::new());
    view(&component.view, &mut names, &mut bound);
    crate::components_frames::extra_framed_reads(component, &mut names);
    let order = derive_order(component, &mut names);
    (names, order)
}

fn derive_order<'a>(c: &'a Component, reads: &mut BTreeSet<&'a str>) -> Vec<usize> {
    let names: BTreeMap<_, _> = c
        .derives
        .iter()
        .enumerate()
        .map(|(i, d)| (d.name.as_str(), i))
        .collect();
    let (mut vis, mut order) = (
        vec![false; c.derives.len()],
        Vec::with_capacity(c.derives.len()),
    );
    fn visit<'a>(
        i: usize,
        c: &'a Component,
        names: &BTreeMap<&str, usize>,
        reads: &mut BTreeSet<&'a str>,
        vis: &mut [bool],
        out: &mut Vec<usize>,
    ) {
        if std::mem::replace(&mut vis[i], true) {
            return;
        }
        let mut dependencies = BTreeSet::new();
        expr_reads(&c.derives[i].expr, &mut dependencies, &mut Vec::new());
        for &name in &dependencies {
            if let Some(&dependency) = names.get(name) {
                visit(dependency, c, names, reads, vis, out);
            }
        }
        reads.extend(dependencies);
        out.push(i);
    }
    for (i, derive) in c.derives.iter().enumerate() {
        if reads.contains(derive.name.as_str()) {
            visit(i, c, &names, reads, &mut vis, &mut order);
        }
    }
    order
}

impl<'a> Lowerer<'a> {
    /// Pass 1: declare `component_defs` rows, synthetic arms, and value-prop derives.
    pub(crate) fn declare_component_defs(
        &mut self,
        called_comps: &'a [Component],
        defs: &BTreeMap<(String, ContextKey), ()>,
        site_contexts: &BTreeMap<(String, Span), ContextKey>,
        body_instances: &BTreeMap<String, Vec<contract_syntax::Instance>>,
    ) -> Result<(), LowerError> {
        let unit = self.b.constant(&Value::Unit);
        self.components.site_contexts = site_contexts.clone();
        let comp_by_name: BTreeMap<&str, (usize, &'a Component)> = called_comps
            .iter()
            .enumerate()
            .skip(1)
            .map(|(ci, c)| (c.name.as_str(), (ci, c)))
            .collect();
        let mut roots = BTreeMap::new();
        for (name, context) in defs.keys() {
            let Some(&(ci, c)) = comp_by_name.get(name.as_str()) else {
                continue;
            };
            let ct = &self.types.components[ci];
            let arm = self
                .b
                .region(RegionKind::When, None, None, 0, unit, unit, 2)
                .1[0];
            let instance = self.sites.as_mut().map_or(0, |sites| {
                let root = *roots.entry(name).or_insert_with(|| {
                    sites.shared_body(c, body_instances.get(name).map(Vec::as_slice))
                });
                sites.region(0, c.span, Some(root));
                root
            });
            let start = self.b.plan().derives.len() as u32;
            let (read, derives) = component_reads(c);
            let mut props = Vec::with_capacity(c.props.len());
            let def_name = context.def_name(&c.name);
            for (pi, p) in c.props.iter().enumerate() {
                let pty = &ct.props[pi];
                let id = if !matches!(pty, contract_types::Ty::Action(_))
                    && read.contains(p.name.as_str())
                {
                    let ty = self.ty_id(pty)?;
                    let id = self.b.derive(&format!("{def_name}::{}", p.name), ty, unit);
                    self.b.set_derive_unsettled(id, Some(arm));
                    Some(id)
                } else {
                    None
                };
                props.push(id);
            }
            let range = DerivesRange {
                start,
                len: self.b.plan().derives.len() as u32 - start,
            };
            let id = self.b.component_def(&def_name, arm, range);

            // Slice-B framed declarations: local slots (owned by `arm`), local actions, and
            // action-prop placeholders. Emits a `component_def_frames` row only when needed
            // so Slice-A pure-display plans remain on `COMPONENTS_FORMAT_DIGEST`.
            let has_action_props = ct
                .props
                .iter()
                .any(|t| matches!(t, contract_types::Ty::Action(_)));
            let has_slot = crate::components_frames::has_children_slot(c);
            let has_nested = !crate::components_frames::direct_use_targets(c).is_empty();
            let framed = !c.states.is_empty()
                || !c.actions.is_empty()
                || has_action_props
                || has_slot
                || has_nested;

            let slots_start = self.b.plan().slots.len() as u32;
            let mut slots = Vec::with_capacity(c.states.len());
            for (si, s) in c.states.iter().enumerate() {
                let ty = self.ty_id(&ct.slots[si])?;
                let slot_name = format!("{def_name}::{}", s.name);
                let sid = self.b.slot(&slot_name, ty, unit);
                self.b.set_slot_owner(sid, arm);
                if let Some(sites) = &mut self.sites {
                    sites.slots.push(crate::sites::Declared {
                        name: slot_name,
                        span: s.span,
                        instance,
                        component: None,
                    });
                }
                slots.push(sid);
            }
            let slots_range = SlotsRange {
                start: slots_start,
                len: self.b.plan().slots.len() as u32 - slots_start,
            };

            let mut local_actions = Vec::with_capacity(c.actions.len());
            for (ai, a) in c.actions.iter().enumerate() {
                let mut params: Vec<(String, TypesId)> = Vec::with_capacity(a.params.len());
                for (pi, p) in a.params.iter().enumerate() {
                    params.push((p.name.clone(), self.ty_id(&ct.actions[ai][pi])?));
                }
                let params_ref: Vec<(&str, TypesId)> =
                    params.iter().map(|(n, t)| (n.as_str(), *t)).collect();
                let mut writes: Vec<SlotsId> = a
                    .effects()
                    .iter()
                    .filter_map(|e| {
                        c.states
                            .iter()
                            .position(|s| s.name == e.target)
                            .map(|idx| slots[idx])
                    })
                    .collect();
                self.local_write(&a.body, &mut writes);
                writes.sort_unstable_by_key(|s| s.0);
                writes.dedup();
                let action_name = format!("{def_name}::{}", a.name);
                let aid = self.b.action(&action_name, &params_ref, &writes, unit);
                if let Some(sites) = &mut self.sites {
                    sites.actions.push(crate::sites::Declared {
                        name: action_name,
                        span: a.span,
                        instance,
                        component: None,
                    });
                }
                local_actions.push(aid);
            }

            let action_props_start = self.b.plan().actions.len() as u32;
            let mut action_props = Vec::with_capacity(c.props.len());
            for (pi, p) in c.props.iter().enumerate() {
                let aid = if let contract_types::Ty::Action(Some(param_tys)) = &ct.props[pi] {
                    let mut params: Vec<(String, TypesId)> = Vec::with_capacity(param_tys.len());
                    for (idx, ty) in param_tys.iter().enumerate() {
                        params.push((format!("arg{idx}"), self.ty_id(ty)?));
                    }
                    let params_ref: Vec<(&str, TypesId)> =
                        params.iter().map(|(n, t)| (n.as_str(), *t)).collect();
                    Some(self.b.action(
                        &format!("{def_name}::action::{}", p.name),
                        &params_ref,
                        &[],
                        unit,
                    ))
                } else {
                    None
                };
                action_props.push(aid);
            }
            let action_props_range = ActionsRange {
                start: action_props_start,
                len: self.b.plan().actions.len() as u32 - action_props_start,
            };

            if framed {
                self.b
                    .component_def_frame(id, slots_range, action_props_range);
            }

            self.components.defs.insert(
                (c.name.clone(), *context),
                CompiledDef {
                    id,
                    ci,
                    arm,
                    instance,
                    context: *context,
                    props,
                    action_props,
                    slots,
                    local_actions,
                    framed,
                    derives,
                    component: c,
                },
            );
        }
        Ok(())
    }

    /// Pass 2: lower each declared component's derives and view under its own name
    /// tables, then restore the root's.
    pub(crate) fn lower_component_bodies(&mut self) -> Result<(), LowerError> {
        let mut root = Mappings::new(self.root);
        self.swap_mappings(&mut root);
        let flags = (self.menu_parent, self.button_context);
        let lowered = self.lower_bodies();
        (self.menu_parent, self.button_context) = flags;
        self.components.active_def = None;
        self.swap_mappings(&mut root);
        lowered
    }

    fn lower_bodies(&mut self) -> Result<(), LowerError> {
        let unit = self.b.constant(&Value::Unit);
        let mut child_templates = None;
        for def in self.components.defs.values().cloned().collect::<Vec<_>>() {
            let (c, ct) = (def.component, &self.types.components[def.ci]);
            let scope = self.types.component_scope(c, ct);
            let mut tables = Mappings::new(c);
            tables.slots = def.slots.clone();
            tables.slot_names = crate::root_names::slots(c);
            // Local actions first (matching `c.actions` indices), followed by action-prop placeholders.
            let mut actions = def.local_actions.clone();
            let mut action_names =
                crate::root_names::first(c.actions.iter().map(|a| a.name.as_str()));
            let mut action_prop_types = BTreeMap::new();
            for (pi, (p, aid)) in c.props.iter().zip(&def.action_props).enumerate() {
                if let Some(aid) = aid {
                    let idx = actions.len();
                    actions.push(*aid);
                    action_names.insert(p.name.as_str(), idx);
                    action_prop_types.insert(idx, pi);
                }
            }
            tables.actions = actions;
            tables.action_names = action_names;
            tables.action_prop_types = action_prop_types;
            tables.active = (def.ci, def.props, Some(def.instance));
            self.swap_mappings(&mut tables);
            self.derives = vec![DerivesId(0); c.derives.len()];
            for &di in &def.derives {
                let ty = self.ty_id(&ct.derives[di])?;
                let id = self.b.derive(&c.derives[di].name, ty, unit);
                self.b.set_derive_unsettled(id, Some(def.arm));
                self.derives[di] = id;
            }
            self.components.active_def = Some(def.id);
            (self.menu_parent, self.button_context) = (
                def.context
                    .popover_child
                    .then_some(crate::menu_rows::Parent::Popover),
                None,
            );
            // Compile local state initializers (evaluated in the def's frame upon instance creation).
            for (si, s) in c.states.iter().enumerate() {
                let code = self.expr_code(&s.expr, &scope, 0)?;
                self.b.set_slot_init(def.slots[si], code);
            }
            // Compile def-local derives.
            for &di in &def.derives {
                let code = self.expr_code(&c.derives[di].expr, &scope, 0)?;
                self.b.set_derive_body(self.derives[di], code);
            }
            // Compile def-local actions.
            for (ai, a) in c.actions.iter().enumerate() {
                let mut inner = scope.clone();
                let mut params = Vec::with_capacity(a.params.len());
                for (pi, p) in a.params.iter().enumerate() {
                    let at: u16 = crate::operand(pi, p.span, |most| {
                        format!(
                            "parameter `{}` is number {pi} of action `{}`, past {most}",
                            p.name, a.name
                        )
                    })?;
                    let ty = ct.actions[ai][pi].clone();
                    params.push((
                        p.name.clone(),
                        contract_types::Ref::Param(u32::from(at)),
                        ty,
                    ));
                }
                inner.push(params);
                self.action_body(def.local_actions[ai], &a.body, &inner)?;
            }
            let mut view = std::borrow::Cow::Borrowed(c.view.as_slice());
            if def.context.a11y_merged {
                crate::a11y_merge::mark_merged_view(view.to_mut(), c.span)?;
            } else if crate::a11y_merge::needs_pass(&view) {
                let templates = child_templates.get_or_insert_with(|| {
                    let mut templates = BTreeMap::new();
                    for ((name, _), child) in &self.components.defs {
                        if !child.framed && !templates.contains_key(name) {
                            if let Ok(template) =
                                crate::a11y_merge::component_template(child.component)
                            {
                                templates.insert(name.clone(), template);
                            }
                        }
                    }
                    templates
                });
                crate::a11y_merge::lower_a11y_merge_with_templates(view.to_mut(), Some(templates))
                    .map_err(|mut errs| errs.remove(0))?;
            }
            let outer_arm_owners = std::mem::take(&mut self.sharing.svg_arm_owners);
            self.nodes(&view, None, Some(def.arm), &scope, 0, None)?;
            self.sharing.svg_arm_owners = outer_arm_owners;
            self.swap_mappings(&mut tables);
            self.components.mappings.insert(def.id.0, tables);
        }
        Ok(())
    }

    fn swap_mappings(&mut self, m: &mut Mappings<'a>) {
        use std::mem::swap;
        swap(&mut self.root, &mut m.root);
        swap(&mut self.slots, &mut m.slots);
        swap(&mut self.derives, &mut m.derives);
        swap(&mut self.actions, &mut m.actions);
        swap(&mut self.slot_names, &mut m.slot_names);
        swap(&mut self.action_names, &mut m.action_names);
        let c = &mut self.components;
        swap(&mut c.active_component, &mut m.active.0);
        swap(&mut c.active_props, &mut m.active.1);
        swap(&mut c.active_action_prop_types, &mut m.action_prop_types);
        swap(&mut c.active_instance, &mut m.active.2);
    }

    /// Run `f` under the name tables of the declaration `def` (the root's when `None`).
    pub(crate) fn in_declaration<T>(
        &mut self,
        def: Option<ComponentDefsId>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let Some((id, mut tables)) = def.and_then(|d| self.components.mappings.remove_entry(&d.0))
        else {
            return f(self);
        };
        self.swap_mappings(&mut tables);
        let out = f(self);
        self.swap_mappings(&mut tables);
        self.components.mappings.insert(id, tables);
        out
    }

    /// Lower one `Node::Use` targeting a compiled `ComponentDef`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_component_use(
        &mut self,
        name: &str,
        args: &[Attr],
        children: &[Node],
        span: Span,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        scope: &contract_types::Scope,
        locals: u16,
        parent_tag: Option<&str>,
    ) -> Result<(), LowerError> {
        let context = self
            .components
            .site_contexts
            .get(&(name.to_owned(), span))
            .copied()
            .unwrap_or_default();
        let Some(def) = self.components.defs.get(&(name.to_owned(), context)) else {
            return err(
                "lower-uninlined-use",
                format!("component `{name}` was not inlined"),
                span,
            );
        };
        let (id, component, props, action_props) = (
            def.id,
            def.component,
            def.props.clone(),
            def.action_props.clone(),
        );
        let mut codes = Vec::new();
        for (prop, _) in component
            .props
            .iter()
            .zip(&props)
            .filter(|(_, row)| row.is_some())
        {
            let Some(arg) = args.iter().find(|a| a.name == prop.name) else {
                return err(
                    "lower-missing-prop",
                    format!("missing prop `{}` on `{name}`", prop.name),
                    span,
                );
            };
            codes.push(self.expr_code(&arg.value, scope, locals)?);
        }
        let use_id = self.b.component_use(
            ComponentUsesRow {
                def: id,
                parent,
                arm,
                order,
                args: ArgsRange::default(),
            },
            &codes,
        );
        // Slice-B: emit `component_use_frames` when this def takes action props OR this use
        // supplies `children` for a `slot` / `Node::Children`.
        let mut action_bindings: Vec<(ActionsId, Vec<exact_plan::Code>)> = Vec::new();
        for (prop, aid) in component.props.iter().zip(&action_props) {
            if aid.is_none() {
                continue;
            }
            let Some(arg) = args.iter().find(|a| a.name == prop.name) else {
                return err(
                    "lower-missing-prop",
                    format!("missing action prop `{}` on `{name}`", prop.name),
                    span,
                );
            };
            let Some((aname, curried_exprs)) =
                crate::components_frames::split_action_arg(&arg.value)
            else {
                return err(
                    "lower-action-prop",
                    format!(
                        "action prop `{}` on `{name}` must name an action or `action(args)`",
                        prop.name
                    ),
                    arg.span,
                );
            };
            let Some(&ai) = self.action_names.get(aname) else {
                return err(
                    "lower-unknown-action",
                    format!("`{aname}` is not an action in scope"),
                    arg.span,
                );
            };
            let target = self.actions[ai];
            let mut curried_codes = Vec::with_capacity(curried_exprs.len());
            for ce in curried_exprs {
                curried_codes.push(self.expr_code(ce, scope, locals)?);
            }
            action_bindings.push((target, curried_codes));
        }
        let slot_arm = if !children.is_empty() {
            let unit = self.b.constant(&Value::Unit);
            let fill_arm = self
                .b
                .region(RegionKind::When, None, None, 0, unit, unit, 2)
                .1[0];
            if let Some(sites) = &mut self.sites {
                sites.region(0, span, self.components.active_instance);
            }
            let host_instance = self.sites.as_ref().and_then(|sites| {
                sites.instances.iter().enumerate().find_map(|(idx, inst)| {
                    (inst.component == name && inst.span == Some(span)).then_some(idx as u32)
                })
            });
            if let Some(inst) = host_instance {
                self.site_slot_hosts.push(inst);
            }
            let lowered_fill = self.nodes_ordered(
                children,
                None,
                Some(fill_arm),
                &mut 0,
                scope,
                locals,
                parent_tag,
            );
            if host_instance.is_some() {
                self.site_slot_hosts.pop();
            }
            lowered_fill?;
            Some(fill_arm)
        } else {
            None
        };
        if !action_bindings.is_empty() || slot_arm.is_some() {
            let action_refs: Vec<(ActionsId, &[exact_plan::Code])> = action_bindings
                .iter()
                .map(|(t, c)| (*t, c.as_slice()))
                .collect();
            self.b.component_use_frame(use_id, &action_refs, slot_arm);
        }
        if let Some(sites) = self.sites.as_mut().filter(|sites| sites.capture_uses) {
            let end = sites.extents.get(&span).copied().unwrap_or(span);
            sites.component_uses.push((span, end));
        }
        Ok(())
    }

    /// Lower one `Node::Children` (`slot`) yield site inside a Slice-B compiled component def.
    pub(crate) fn lower_component_slot(
        &mut self,
        span: Span,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
    ) -> Result<(), LowerError> {
        let Some(def) = self.components.active_def else {
            return err(
                "lower-uninlined-use",
                "`children` is inlined away before lowering",
                span,
            );
        };
        self.b.component_slot(ComponentSlotsRow {
            def,
            parent,
            arm,
            order,
        });
        Ok(())
    }
}

#[cfg(test)]
#[path = "components_tests.rs"]
mod admission_tests;
