use super::index::{eval_literal, ChildItem, PlanIndex};
use super::*;
use exact_kernel_style::{PropId, PropValue};

pub(super) type SharedToken = Rc<(Vec<String>, String)>;
pub(super) type SharedFrames = Rc<[Rc<DevFrame>]>;

struct NodeTemplate {
    static_style: Option<Box<StyleProps>>,
    static_tokens: Vec<(StyleId, SharedToken)>,
    static_props: Vec<(PropId, PropValue)>,
    dynamic_bindings: Vec<exact_plan::BindingsId>,
}

pub(super) struct Builder<'a> {
    pub(super) plan: &'a Plan,
    pub(super) index: &'a PlanIndex,
    pub(super) eval: &'a EvalState,
    pub(super) ops: Vec<Op>,
    pub(super) next_id: ViewId,
    /// Dense table indexed by `(view_id - 1) as usize`.
    pub(super) sites: Vec<(NodesId, SharedFrames)>,
    pub(super) tokens: HashMap<(ViewId, StyleId), SharedToken>,
    /// Sparse non-zero mode tuples (`view_tuple_at` defaults to 0).
    pub(super) tuples: HashMap<ViewId, u32>,
    pub(super) collections: HashMap<ViewId, SsrCollection>,
    pub(super) active_regions: BTreeSet<(RegionsId, usize, Option<ComponentUsesId>)>,
    pub(super) journal: Vec<String>,
    keyframes: bridge::KeyframesTable,
    node_has_mode: Vec<u8>,
    templates: HashMap<(NodesId, u32), NodeTemplate>,
    frames: Vec<Rc<DevFrame>>,
    frames_cached: Option<SharedFrames>,
    slot_links: Vec<DevSlotLink>,
}

type DevSlotLink = (
    exact_plan::ComponentDefsId,
    Option<ArmsId>,
    Vec<Rc<DevFrame>>,
    Option<ComponentUsesId>,
);

fn eval_prop(plan: &Plan, id: u16, val: &Value) -> Result<(PropId, PropValue), String> {
    let (prop, val) = bridge::prop_value(id, val).map_err(|r| {
        let name = PropId::from_wire(id).map_or("prop", |p| p.name());
        format!("({name}) invalid: {r:?}")
    })?;
    let val = bridge::icon_source(plan, prop, val);
    Ok((
        prop,
        bridge::atom_face_paint(plan, prop, val, &mut Vec::new()),
    ))
}

fn apply_style_binding(
    plan: &Plan,
    b: &exact_plan::BindingsRow,
    val: &Value,
    patch: &mut StyleProps,
) -> Result<Option<SharedToken>, ()> {
    let (res, names) = if !plan.theme.is_empty() && val.as_str().is_some() {
        exact_kernel_style::style::theme::recorded(|| {
            bridge::set_binding_style(patch, b, val, plan)
        })
    } else {
        (bridge::set_binding_style(patch, b, val, plan), Vec::new())
    };
    res.map_err(|_| ())?;
    Ok((!names.is_empty()).then(|| {
        let names_vec: Vec<String> = names.into_iter().map(Into::into).collect();
        let text = val
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| names_vec[0].clone());
        Rc::new((names_vec, text))
    }))
}

impl<'a> Builder<'a> {
    pub(super) fn new(plan: &'a Plan, index: &'a PlanIndex, eval: &'a EvalState) -> Self {
        let est = plan.nodes.len().max(16);
        Self {
            plan,
            index,
            eval,
            ops: Vec::with_capacity(est * 3),
            next_id: 1,
            sites: Vec::with_capacity(est),
            tokens: HashMap::new(),
            tuples: HashMap::new(),
            collections: HashMap::new(),
            active_regions: BTreeSet::new(),
            journal: Vec::new(),
            keyframes: bridge::keyframes(plan),
            node_has_mode: vec![0; plan.nodes.len()],
            templates: HashMap::with_capacity(plan.nodes.len()),
            frames: Vec::new(),
            frames_cached: None,
            slot_links: Vec::new(),
        }
    }

    fn push_frame(&mut self, kind: FrameKind) {
        self.frames.push(Rc::new(DevFrame::new(kind)));
        self.frames_cached = None;
    }

    fn pop_frame(&mut self) {
        self.frames_cached = None;
        self.frames.pop();
    }

    fn frames_snapshot(&mut self) -> SharedFrames {
        Rc::clone(
            self.frames_cached
                .get_or_insert_with(|| Rc::from(self.frames.as_slice())),
        )
    }

    pub(super) fn build_roots(&mut self) {
        let prev_tuple = bridge::set_tuple(0);
        let theme_table =
            (!self.plan.theme.is_empty()).then(|| bridge::theme_table_at(self.plan, 0));
        let _theme_scope = theme_table
            .as_ref()
            .map(exact_kernel_style::style::theme::bind);
        let mut roots = Vec::new();
        self.collect_children_into(None, None, 0, None, &mut roots);
        self.ops
            .extend(roots.into_iter().map(|id| Op::AttachRoot { id }));
        bridge::set_tuple(prev_tuple);
    }

    fn collect_children_into(
        &mut self,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        tuple: u32,
        use_id: Option<ComponentUsesId>,
        out: &mut Vec<ViewId>,
    ) {
        let items = self.index.children(parent, arm);
        out.reserve(items.len());
        for &item in items {
            match item {
                ChildItem::Node(node_id) => out.push(self.emit_node(node_id, tuple, use_id)),
                ChildItem::Region(region_id) => self.emit_region(region_id, tuple, use_id, out),
                ChildItem::Use(cid) => {
                    let u = self.plan.component_use(cid);
                    let def = self.plan.component_def(u.def);
                    let carrier_region = self.plan.arm(def.arm).region.0;
                    let mut args = HashMap::with_capacity(u.args.len as usize);
                    let mut values = HashMap::with_capacity(u.args.len as usize);
                    for (arg_idx, arg_id) in u.args.iter().enumerate() {
                        let arg = self.plan.arg(arg_id);
                        if let Some(prop_id) = def.props.iter().nth(arg_idx) {
                            args.insert(prop_id.0, arg.expr);
                            if let Ok(val) = self.eval.eval_in(self.plan, arg.expr, &self.frames) {
                                values.insert(prop_id.0, val);
                            }
                        }
                    }
                    let slot_arm = self.plan.use_frame(cid).and_then(|uf| uf.slot_arm);
                    let caller_frames = slot_arm.map(|_| self.frames.clone()).unwrap_or_default();
                    self.push_frame(FrameKind::ComponentUse {
                        carrier_region,
                        args,
                        values,
                    });
                    self.init_arm_slots(def.arm);
                    self.slot_links
                        .push((u.def, slot_arm, caller_frames, use_id));
                    self.collect_children_into(None, Some(def.arm), tuple, Some(cid), out);
                    self.slot_links.pop();
                    self.pop_frame();
                }
                ChildItem::Slot(slot_id) => {
                    let def = self.plan.component_slots[slot_id.0 as usize].def;
                    let Some(pos) = self.slot_links.iter().rposition(|l| l.0 == def) else {
                        continue;
                    };
                    let Some(slot_arm) = self.slot_links[pos].1 else {
                        continue;
                    };
                    let (mut saved_frames, caller_use) =
                        (self.slot_links[pos].2.clone(), self.slot_links[pos].3);
                    let saved_cached = self.frames_cached.take();
                    let tail = self.slot_links.split_off(pos);
                    std::mem::swap(&mut self.frames, &mut saved_frames);
                    self.collect_children_into(None, Some(slot_arm), tuple, caller_use, out);
                    std::mem::swap(&mut self.frames, &mut saved_frames);
                    self.frames_cached = saved_cached;
                    self.slot_links.extend(tail);
                }
            }
        }
    }

    fn init_arm_slots(&mut self, arm: ArmsId) {
        let Some(owned_slots) = self.index.slots_by_owner.get(&arm) else {
            return;
        };
        for &sid in owned_slots {
            if let Ok(v) = self
                .eval
                .eval_in(self.plan, self.plan.slot(sid).init, &self.frames)
            {
                self.frames
                    .last_mut()
                    .and_then(Rc::get_mut)
                    .expect("initialize slots before sharing the new arm frame")
                    .slots
                    .insert(sid.0, v);
            }
        }
    }

    fn push_row_frame(&mut self, region_id: RegionsId, key_code: Code, item: &Value, index: usize) {
        self.push_frame(FrameKind::Row {
            region: region_id.0,
            item: item.clone(),
            index,
            key: (key_code.len == 0)
                .then(|| index.to_string())
                .unwrap_or_default(),
            key_value: Value::Number(index as f64),
        });
        if key_code.len == 0 {
            return;
        }
        let next = self
            .eval
            .eval_in(self.plan, key_code, &self.frames)
            .map_or_else(
                |_| (index.to_string(), Value::Number(index as f64)),
                |v| {
                    let mut s = String::new();
                    exact_core_plan::untyped(&v, &mut s);
                    (s, v)
                },
            );
        if let Some(DevFrame {
            kind: FrameKind::Row { key, key_value, .. },
            ..
        }) = self.frames.last_mut().and_then(Rc::get_mut)
        {
            (*key, *key_value) = next;
        }
    }

    fn emit_region(
        &mut self,
        region_id: RegionsId,
        tuple: u32,
        use_id: Option<ComponentUsesId>,
        out: &mut Vec<ViewId>,
    ) {
        let r = self.plan.region(region_id);
        let Ok(subject) = self.eval.eval_in(self.plan, r.subject, &self.frames) else {
            return;
        };
        match r.kind {
            RegionKind::When | RegionKind::Match => {
                let (idx, bound) = match (r.kind, subject) {
                    (RegionKind::When, Value::Bool(true)) => (0, None),
                    (RegionKind::When, _) => (1, None),
                    (RegionKind::Match, Value::Option(Some(v))) => (0, Some((*v).clone())),
                    (RegionKind::Match, Value::Option(None)) => (1, None),
                    _ => return,
                };
                if let Some(arm) = r.arms.iter().nth(idx) {
                    self.active_regions.insert((region_id, idx, use_id));
                    let region = region_id.0;
                    self.push_frame(match bound {
                        Some(value) => FrameKind::Bound {
                            region,
                            arm: idx,
                            value,
                        },
                        None => FrameKind::When { region, arm: idx },
                    });
                    self.init_arm_slots(arm);
                    self.collect_children_into(None, Some(arm), tuple, use_id, out);
                    self.pop_frame();
                }
            }
            RegionKind::Each => {
                let (Value::List(items), Some(arm)) = (subject, r.arms.iter().next()) else {
                    return;
                };
                if !items.is_empty() {
                    self.active_regions.insert((region_id, 0, use_id));
                    out.reserve(items.len());
                }
                for (index, item) in items.iter().enumerate() {
                    self.push_row_frame(region_id, r.key, item, index);
                    self.init_arm_slots(arm);
                    self.collect_children_into(None, Some(arm), tuple, use_id, out);
                    self.pop_frame();
                }
            }
        }
    }

    fn build_template(&self, node_id: NodesId) -> NodeTemplate {
        let (mut static_style, mut has_style, mut dyn_p, mut dyn_s) = (None, false, false, false);
        let (mut static_tokens, mut static_props, mut dynamic_bindings) =
            (Vec::new(), Vec::new(), Vec::new());
        for b_id in self.plan.node(node_id).bindings.iter() {
            let b = self.plan.binding(b_id);
            let Some(val) = eval_literal(self.plan, b.expr) else {
                dyn_p |= b.kind == BindingKind::Prop;
                dyn_s |= b.kind == BindingKind::Style;
                dynamic_bindings.push(b_id);
                continue;
            };
            match b.kind {
                BindingKind::Prop => match (!dyn_p).then(|| eval_prop(self.plan, b.id, &val)) {
                    Some(Ok(pair)) => static_props.push(pair),
                    _ => {
                        dyn_p = true;
                        dynamic_bindings.push(b_id);
                    }
                },
                BindingKind::Style => {
                    let Some(sid) = StyleId::from_bit(u32::from(b.id)) else {
                        continue;
                    };
                    if dyn_s || matches!(sid, StyleId::Animation | StyleId::ExitAnimation) {
                        dyn_s = true;
                        dynamic_bindings.push(b_id);
                        continue;
                    }
                    let patch = static_style.get_or_insert_with(|| Box::new(StyleProps::default()));
                    match apply_style_binding(self.plan, &b, &val, patch) {
                        Ok(tok) => {
                            has_style = true;
                            if let Some(tok) = tok {
                                static_tokens.push((sid, tok));
                            }
                        }
                        Err(()) => {
                            dyn_s = true;
                            dynamic_bindings.push(b_id);
                        }
                    }
                }
            }
        }
        NodeTemplate {
            static_style: has_style.then_some(static_style).flatten(),
            static_tokens,
            static_props,
            dynamic_bindings,
        }
    }

    fn emit_node(
        &mut self,
        node_id: NodesId,
        parent_tuple: u32,
        use_id: Option<ComponentUsesId>,
    ) -> ViewId {
        let id = self.next_id;
        self.next_id += 1;
        let row = self.plan.node(node_id);
        let node_type = NodeType::from_wire(row.node_type).unwrap_or(NodeType::View);
        self.ops.push(Op::CreateView { id, node_type });

        let mut tuple = parent_tuple;
        let mode_flag = &mut self.node_has_mode[node_id.0 as usize];
        if *mode_flag != 1 {
            let mut found = false;
            for b_id in row.bindings.iter() {
                let b = self.plan.binding(b_id);
                if b.kind == BindingKind::Style && b.id == StyleId::Mode as u16 {
                    found = true;
                    if let Some(next) = self
                        .eval
                        .eval_in(self.plan, b.expr, &self.frames)
                        .ok()
                        .and_then(|v| bridge::pinned(self.plan, v.as_str()?, parent_tuple))
                    {
                        tuple = next;
                    }
                }
            }
            *mode_flag = if found { 2 } else { 1 };
        }

        let switched = tuple != parent_tuple;
        let prev_tuple = switched.then(|| bridge::set_tuple(tuple));
        let theme_table = (switched && !self.plan.theme.is_empty())
            .then(|| bridge::theme_table_at(self.plan, tuple));
        let _theme_scope = theme_table
            .as_ref()
            .map(exact_kernel_style::style::theme::bind);

        if !self.templates.contains_key(&(node_id, tuple)) {
            let tpl = self.build_template(node_id);
            self.templates.insert((node_id, tuple), tpl);
        }
        let tpl = &self.templates[&(node_id, tuple)];
        for &(prop, ref value) in &tpl.static_props {
            let value = value.clone();
            self.ops.push(Op::SetProp { id, prop, value });
        }
        for (s, t) in &tpl.static_tokens {
            self.tokens.insert((id, *s), Rc::clone(t));
        }
        let mut style_patch = tpl.static_style.clone();
        let mut has_style = style_patch.is_some();
        for &b_id in &tpl.dynamic_bindings {
            let b = self.plan.binding(b_id);
            let val = match self.eval.eval_in(self.plan, b.expr, &self.frames) {
                Ok(val) => val,
                Err(err) => {
                    self.journal
                        .push(format!("binding {} trapped: {err}", b_id.0));
                    continue;
                }
            };
            match b.kind {
                BindingKind::Prop => match eval_prop(self.plan, b.id, &val) {
                    Ok((prop, value)) => self.ops.push(Op::SetProp { id, prop, value }),
                    Err(msg) => self.journal.push(format!("binding {} {msg}", b_id.0)),
                },
                BindingKind::Style => {
                    let Some(style_id) = StyleId::from_bit(u32::from(b.id)) else {
                        continue;
                    };
                    let patch = style_patch.get_or_insert_with(|| Box::new(StyleProps::default()));
                    match apply_style_binding(self.plan, &b, &val, patch) {
                        Ok(tok) => {
                            has_style = true;
                            if let Some(tok) = tok {
                                self.tokens.insert((id, style_id), tok);
                            }
                        }
                        Err(())
                            if !matches!(val, Value::Option(None))
                                && !bridge::unsets(b.id, &val) =>
                        {
                            let mut shown = String::new();
                            exact_plan::value::untyped_json(&val, &mut shown);
                            let name = style_id.name().replace('_', "-");
                            self.journal
                                .push(format!("view {id}: invalid {name} value {shown}; unset"));
                        }
                        Err(()) => {}
                    }
                }
            }
        }

        if switched
            && style_patch
                .as_ref()
                .is_none_or(|p| !p.written.has(StyleId::TextColor))
        {
            let patch = style_patch.get_or_insert_with(|| Box::new(StyleProps::default()));
            patch.mask.set(StyleId::TextColor);
            patch.written.clear(StyleId::TextColor);
            has_style = true;
        }
        if has_style {
            let mut patch = style_patch.expect("style patch initialized");
            if patch.mask.has(StyleId::Animation) {
                self.journal
                    .extend(self.keyframes.resolve(&mut patch.animation));
            }
            if patch.mask.has(StyleId::ExitAnimation) {
                self.journal
                    .extend(self.keyframes.resolve(&mut patch.rare.exit_animation));
            }
            self.ops.push(Op::SetStyle { id, patch });
        }
        if tuple != 0 {
            self.tuples.insert(id, tuple);
        }
        debug_assert_eq!(self.sites.len() + 1, id as usize);
        let frames = self.frames_snapshot();
        self.sites.push((node_id, frames));

        let mut children = Vec::new();
        if node_type == NodeType::List {
            self.emit_list_children(node_id, id, row.arm, tuple, use_id, &mut children);
        } else {
            self.collect_children_into(Some(node_id), row.arm, tuple, use_id, &mut children);
        }
        if !children.is_empty() {
            self.ops.push(Op::SetChildren { id, children });
        }
        if let Some(prev) = prev_tuple {
            bridge::set_tuple(prev);
        }
        id
    }

    fn emit_list_children(
        &mut self,
        node_id: NodesId,
        list_view: ViewId,
        arm: Option<ArmsId>,
        tuple: u32,
        use_id: Option<ComponentUsesId>,
        children: &mut Vec<ViewId>,
    ) {
        let Some(region_id) = self.index.each_by_parent[node_id.0 as usize] else {
            self.collect_children_into(Some(node_id), arm, tuple, use_id, children);
            return;
        };
        let r = self.plan.region(region_id);
        let (mut count, mut rows) = (0, Vec::new());
        if let Ok(Value::List(items)) = self.eval.eval_in(self.plan, r.subject, &self.frames) {
            count = items.len();
            if let Some(row_arm) = r.arms.iter().next() {
                if !items.is_empty() {
                    self.active_regions.insert((region_id, 0, use_id));
                }
                let cap = items.len().min(32);
                rows.reserve(cap);
                children.reserve(cap);
                for (index, item) in items.iter().take(cap).enumerate() {
                    self.push_row_frame(region_id, r.key, item, index);
                    self.init_arm_slots(row_arm);
                    let before = children.len();
                    self.collect_children_into(None, Some(row_arm), tuple, use_id, children);
                    self.pop_frame();
                    if let Some(&root) = children.get(before) {
                        rows.push(SsrCollectionRow { index, root });
                    }
                }
            }
        }
        rows.shrink_to_fit();
        self.collections
            .insert(list_view, SsrCollection { count, rows });
    }
}
