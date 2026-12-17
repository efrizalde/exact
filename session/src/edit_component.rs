//! The plan and its source map prove that a binding names an authored literal.
use super::*;
use contract::resolved_use::UseViews;
use exact_plan::{BindingKind, ComponentUsesId, NodesId, Opcode};

fn same_start(a: Span, b: Span) -> bool {
    (a.line, a.col) == (b.line, b.col)
}

impl Compiled<'_> {
    pub(super) fn component_targets(
        &self,
        calls: &Calls<'_>,
        files: &SourceFiles<'_>,
        id: &str,
        excluded: &IdExclusions,
        targets: &mut Targets,
    ) {
        let views = UseViews::new(self.plan);
        let excluded_sites = files
            .iter()
            .flat_map(|(path, (_, file))| {
                test_ids(file)
                    .filter(move |(_, attr)| !may_name(&attr.value, id))
                    .map(move |(span, _)| (path.as_path(), span.line, span.col))
            })
            .collect::<BTreeSet<_>>();
        for view in views.nodes() {
            let Some(use_id) = view.use_id else { continue };
            let Some(binding) = view.id_binding() else {
                continue;
            };
            if single_value(self.plan.code(binding.expr)).is_some_and(|op| op.op == Opcode::Str) {
                // A literal on the declaration already contributed its authored target.
                continue;
            }
            if self
                .map
                .node(view.node.0 as usize)
                .is_some_and(|(path, (head, _))| {
                    excluded_sites.contains(&(path, head.line, head.col))
                })
            {
                continue;
            }
            let Some((path, (head, end))) = view.use_source(self.map) else {
                continue;
            };
            let alias = view.argument_alias(binding.expr);
            let arg = alias
                .and_then(|(name, _)| calls.get(path, head)?.1.iter().find(|arg| arg.name == name));
            let static_id = view.test_id();
            let target = || Target {
                path: path.into(),
                head,
                at: arg.map_or(head, |arg| arg.value.span()),
                component: Some((view.node.0 as usize, use_id)),
                argument: alias.map(|(name, _)| (name.to_owned(), end)),
            };
            if static_id.as_deref().is_some_and(|literal| literal != id) {
                continue;
            }
            match arg.map(|a| &a.value) {
                Some(Expr::Str(..)) | None if static_id.as_deref() == Some(id) => {
                    targets.literal.push(target());
                }
                Some(value)
                    if !may_name(value, id)
                        || alias.is_some_and(|(_, code)| self.id_excludes(code, id, excluded)) => {}
                _ => targets.computed.push(target()),
            }
        }
    }

    pub(super) fn argument_edit(
        &self,
        graph: &Sources,
        files: &SourceFiles<'_>,
        calls: &Calls<'_>,
        (index, use_id): (usize, ComponentUsesId),
        property: &str,
        change: StyleChange<&str>,
        expect: Option<&str>,
    ) -> Result<Option<(PathBuf, String, Vec<String>, Span, Range<usize>)>, Refusal> {
        let unavailable = || {
            Refusal::Target(
                "The component use has no authored source. Reopen the app before editing.".into(),
            )
        };
        let views = UseViews::new(self.plan);
        let view = views
            .resolve(NodesId(index as u32), Some(use_id))
            .ok_or_else(unavailable)?;
        let (path, (head, end)) = view.use_source(self.map).ok_or_else(unavailable)?;
        let (local_head, args) = calls.get(path, head).ok_or_else(unavailable)?;
        if !path.starts_with(graph.root()) {
            return Err(Refusal::Target(
                "The component use is outside this app. Edit it in its owning app.".into(),
            ));
        }
        let name = graph.name_at(path).ok_or_else(unavailable)?;
        let (text, file) = &files[path];
        let refusal = |message| {
            let range = byte_range(text, head, end);
            Refusal::TargetAt(
                message,
                exact_diag::Range::in_text(name, text, range.start, range.end),
            )
        };
        let (binding_path, (binding_head, _)) = self.map.node(index).ok_or_else(unavailable)?;
        let (_, binding_file) = files.get(binding_path).ok_or_else(unavailable)?;
        let attr = nodes(binding_file).find_map(|node| match node {
            Node::Element { attrs, span, .. } if same_start(*span, binding_head) => attrs
                .iter()
                .find(|attr| attr.name == property && attr.written),
            _ => None,
        });
        let Some(attr) = attr else { return Ok(None) };
        if matches!(attr.value, Expr::Str(..)) || numeric_argument(&attr.value) {
            return Ok(None);
        }
        let rows = if property == "testId" {
            &[][..]
        } else {
            let Some(contract_lower::tags::AttrTarget::Styles(rows)) =
                contract_lower::style_names::lookup(property)
            else {
                return Err(Refusal::Type(format!(
                    "`{property}` is no style property an element authors; set one such as `gap`"
                )));
            };
            rows
        };
        // A removal is refused for why the binding is not an argument's before it is refused
        // for being one.
        let replacement = match change {
            StyleChange::Set(value) if property == "testId" => {
                Some(serde_json::Value::String(value.to_owned()).to_string())
            }
            StyleChange::Set(value) => Some(literal(property, rows, value)?),
            StyleChange::Remove => None,
        };

        let mut prop = None;
        for binding in view.bindings() {
            let row = exact_kernel_style::StyleId::from_bit(binding.id.into());
            let matches = match binding.kind {
                BindingKind::Prop => {
                    property == "testId" && binding.id == exact_kernel_style::PropId::TestId as u16
                }
                BindingKind::Style => row.is_some_and(|row| rows.contains(&row)),
            };
            if matches {
                let authored = binding.written
                    && match binding.kind {
                        BindingKind::Prop => true,
                        BindingKind::Style => row
                            .and_then(|row| self.map.written_style(index, row))
                            .is_some_and(|w| w.name == attr.name && same_start(w.span, attr.span)),
                    };
                let origin = view.argument_alias(binding.expr).map(|(name, _)| name);
                if !authored || origin.is_none() || prop.is_some_and(|prior| Some(prior) != origin)
                {
                    prop = None;
                    break;
                }
                prop = origin;
            }
        }
        let Some(prop) = prop else {
            return Err(refusal(format!("`{property}` does not read one component argument as its value. Edit its source expression in Contract.")));
        };
        let Some(mut replacement) = replacement else {
            return Err(refusal(format!("`{property}` is supplied by a component argument. Edit the component binding in Contract to remove it.")));
        };
        let arg = args
            .iter()
            .find(|a| a.name == prop)
            .ok_or_else(unavailable)?;
        match &arg.value {
            Expr::Str(s, _) if !rows.iter().any(|&row| self.reads_style_name(s, row)) => {
                if !replacement.starts_with('"') {
                    replacement = serde_json::Value::String(replacement).to_string();
                }
            }
            value if numeric_argument(value) => {}
            _ => return Err(refusal(format!("Component argument `{prop}` for `{property}` is computed. Edit its source expression in Contract."))),
        }
        let (at, last) = file.names.expression(&arg.value).ok_or_else(unavailable)?;
        let cut = byte_range(text, at, last);
        if expect.is_some_and(|expected| text[cut.clone()] != *expected) {
            return Err(expectation_refusal(name, text, cut));
        }
        let mut after = text.to_string();
        after.replace_range(cut.clone(), &replacement);
        let parsed = &mut file.clone();
        if !proves_edit(
            text,
            &after,
            &cut,
            parsed,
            local_head,
            prop,
            Some(&replacement),
        ) {
            return Err(refusal(format!("Cannot prove the edit changes only component argument `{prop}`. Edit it in Contract.")));
        }
        Ok(Some((
            path.into(),
            after,
            changed_lines(text, cut.clone(), &replacement),
            at,
            cut,
        )))
    }
}

pub(super) struct Compiled<'a> {
    pub(super) plan: &'a exact_plan::Plan,
    pub(super) map: &'a contract::SourceMap,
}

impl Compiled<'_> {
    fn nodes_at<'a>(&'a self, path: &'a Path, head: Span) -> impl Iterator<Item = usize> + 'a {
        (0..self.plan.nodes.len()).filter(move |&index| {
            self.map
                .node(index)
                .is_some_and(|(file, (span, _))| file == path && same_start(span, head))
        })
    }

    pub(super) fn excludes_id(
        &self,
        path: &Path,
        head: Span,
        id: &str,
        excluded: &IdExclusions,
    ) -> bool {
        let views = UseViews::new(self.plan);
        let mut nodes = self.nodes_at(path, head).peekable();
        nodes.peek().is_some()
            && nodes.all(|index| {
                self.map.node_component(index).is_some()
                    || views
                        .resolve(NodesId(index as u32), None)
                        .is_some_and(|view| {
                            view.test_id().is_some_and(|literal| literal != id)
                                || view.id_binding().is_some_and(|binding| {
                                    self.id_excludes(binding.expr, id, excluded)
                                })
                        })
            })
    }

    fn value_instruction(
        &self,
        expr: exact_plan::Code,
    ) -> Option<exact_plan::bytecode::Instruction> {
        single_value(self.plan.read_code(self.plan.code(expr)).0)
    }

    fn id_excludes(&self, expr: exact_plan::Code, id: &str, excluded: &IdExclusions) -> bool {
        use exact_plan::{Opcode, StrId};
        // A forwarded prop reads as a placeholder after read_code follows the derive.
        if let Some(load) =
            single_value(self.plan.code(expr)).filter(|op| op.op == Opcode::LoadDerive)
        {
            if let Some(&different) = excluded.props.get(&(load.args[0] as u32)) {
                return different;
            }
        }
        self.value_instruction(expr)
            .is_some_and(|value| match value.op {
                Opcode::Str => self.plan.str(StrId(value.args[0] as u32)) != id,
                Opcode::LoadSlot => excluded.slots.contains(&(value.args[0] as u32)),
                _ => false,
            })
    }

    pub(super) fn literal(
        &self,
        path: &Path,
        head: Span,
        attr: &Attr,
        rows: &[exact_kernel_style::StyleId],
    ) -> bool {
        use exact_plan::{BindingKind, Opcode, StrId};
        let mut found = false;
        let sites: BTreeSet<_> = self.nodes_at(path, head).collect();
        let views = UseViews::new(self.plan);
        for view in views
            .nodes()
            .filter(|view| sites.contains(&(view.node.0 as usize)))
        {
            let index = view.node.0 as usize;
            let mut written = false;
            for binding in view.bindings() {
                if binding.kind != BindingKind::Style || !binding.written {
                    continue;
                }
                let Some(row) = exact_kernel_style::StyleId::from_bit(binding.id.into()) else {
                    continue;
                };
                if !rows.contains(&row) {
                    continue;
                }
                let authored_here = self.map.written_style(index, row).is_some_and(|origin| {
                    origin.name == attr.name && same_start(origin.span, attr.span)
                });
                if !authored_here {
                    return false;
                }
                written = true;
                let Some(value) = self.value_instruction(binding.expr) else {
                    return false;
                };
                match value.op {
                    Opcode::Number => {}
                    Opcode::Str => {
                        let text = self.plan.str(StrId(value.args[0] as u32));
                        if self.reads_style_name(text, row) {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            if !written {
                return false;
            }
            found = true;
        }
        // An omitted or uninstantiated binding has no lowered literal to edit.
        found && (matches!(attr.value, Expr::Str(..)) || numeric_argument(&attr.value))
    }

    fn reads_style_name(&self, text: &str, row: exact_kernel_style::StyleId) -> bool {
        use exact_kernel_style::style::{roles, scale, theme};
        let colors = theme::admits(theme::Kind::Color, row);
        let mentions = |name: &str| contract::forma_uses::names(text, name);
        self.plan.theme.iter().any(|token| {
            theme::Kind::of(token.kind).is_some_and(|kind| theme::admits(kind, row))
                && (mentions(self.plan.str(token.name))
                    || (self.plan.str(token.role) != "" && mentions(self.plan.str(token.role))))
        }) || ((theme::admits(theme::Kind::Length, row)
            || matches!(
                row.codec(),
                exact_kernel_style::StyleCodec::BoxShadow
                    | exact_kernel_style::StyleCodec::TextShadow
            ))
            && !scale::named_in(text).is_empty())
            || (colors
                && (roles::role(text).is_some()
                    || text
                        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ','))
                        .any(|word| roles::role(word).is_some())))
    }
}

/// Slots and forwarded props proven to exclude the requested test id.
/// A single computed or matching argument prevents exclusion for the whole body.
#[derive(Default)]
pub(super) struct IdExclusions {
    slots: BTreeSet<u32>,
    props: BTreeMap<u32, bool>,
}

impl IdExclusions {
    pub(super) fn new(compiled: &Compiled<'_>, files: &SourceFiles<'_>, id: &str) -> Self {
        let writes: BTreeSet<_> = compiled
            .plan
            .writes
            .iter()
            .map(|write| write.slot)
            .collect();
        let mut slots = BTreeSet::new();
        for (i, slot) in compiled.plan.slots.iter().enumerate() {
            if slot.late || slot.persist {
                continue;
            }
            let Some((path, at)) = compiled.map.declared(compiled.plan.str(slot.name)) else {
                continue;
            };
            let Some((_, source)) = files.get(path) else {
                continue;
            };
            let state = source
                .components
                .iter()
                .chain(&source.members)
                .flat_map(|component| &component.states)
                .find(|state| (state.span.line, state.span.col) == (at.line, at.col));
            let different = match state.map(|state| &state.expr) {
                Some(Expr::Typed(_, TypeExpr::Enum(values, _), _)) => {
                    !values.iter().any(|v| v == id)
                }
                Some(_) if !writes.contains(&exact_plan::SlotsId(i as u32)) => {
                    compiled.value_instruction(slot.init).is_some_and(|v| {
                        v.op == Opcode::Str
                            && compiled.plan.str(exact_plan::StrId(v.args[0] as u32)) != id
                    })
                }
                _ => false,
            };
            if different {
                slots.insert(i as u32);
            }
        }
        let plan = compiled.plan;
        let mut props = BTreeMap::new();
        for call in plan.component_uses.iter() {
            let def = plan.component_def(call.def);
            for (prop, arg) in def.props.iter().zip(call.args.iter()) {
                let excluded = single_value(plan.code(plan.arg(arg).expr)).is_some_and(|v| {
                    v.op == Opcode::Str && plan.str(exact_plan::StrId(v.args[0] as u32)) != id
                });
                *props.entry(prop.0).or_insert(true) &= excluded;
            }
        }
        Self { slots, props }
    }
}

fn single_value(code: &[u8]) -> Option<exact_plan::bytecode::Instruction> {
    let mut ops = exact_plan::bytecode::instructions(code);
    match (ops.next(), ops.next(), ops.next()) {
        (Some(Ok(value)), Some(Ok(end)), None) if end.op == Opcode::Return => Some(value),
        _ => None,
    }
}

pub(super) struct Calls<'a>(BTreeMap<(&'a Path, u32, u32), (Span, &'a [Attr])>);

impl<'a> Calls<'a> {
    pub(super) fn new(files: &'a SourceFiles<'_>, mut visit: impl FnMut()) -> Self {
        let mut calls = BTreeMap::new();
        for (path, (_, file)) in files {
            for node in nodes(file) {
                if let Node::Use { span, args, .. } = node {
                    visit();
                    calls.insert(
                        (path.as_path(), span.line, span.col),
                        (*span, args.as_slice()),
                    );
                }
            }
        }
        Self(calls)
    }

    fn get(&self, path: &Path, head: Span) -> Option<(Span, &'a [Attr])> {
        self.0.get(&(path, head.line, head.col)).copied()
    }
}

fn numeric_argument(value: &Expr) -> bool {
    matches!(value, Expr::Number(..))
        || matches!(value,
        Expr::Unary(contract_syntax::UnOp::Neg, leaf, _) if matches!(**leaf, Expr::Number(..)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn resolving_the_last_call_indexes_each_authored_call_once() {
        for count in [50, 400] {
            let app = tempfile::tempdir().unwrap();
            let path = app.path().join("app.contract");
            let mut source = "component App\n  view\n    column\n".to_owned();
            for i in 0..count {
                source += &format!("      Badge(id=\"badge-{i}\", alpha=0.5)\n");
            }
            source += "component Badge\n  props\n    id: string\n    alpha: number\n  view\n    text id testId=id opacity=alpha\n";
            std::fs::write(&path, &source).unwrap();
            let path = path.canonicalize().unwrap();
            let graph = Sources::read(app.path()).unwrap();
            let (plan, map) = contract::compile_path_mapped(&path).unwrap();
            let compiled = Compiled {
                plan: &plan,
                map: &map,
            };
            let files = SourceFiles::from([(path, (source.as_str(), parse(&source).unwrap()))]);
            let visits = Cell::new(0);
            let start = std::time::Instant::now();
            let calls = Calls::new(&files, || visits.set(visits.get() + 1));
            let id = format!("badge-{}", count - 1);
            let mut targets = Targets::default();
            compiled.component_targets(&calls, &files, &id, &IdExclusions::default(), &mut targets);
            let target = targets
                .only(&id, |path| graph.name_at(path).unwrap().into())
                .unwrap();
            let (_, after, _, _, _) = compiled
                .argument_edit(
                    &graph,
                    &files,
                    &calls,
                    target.component.unwrap(),
                    "opacity",
                    StyleChange::Set("0.75"),
                    None,
                )
                .unwrap()
                .expect("the style reads its argument");
            assert_eq!(
                after,
                source.replace(
                    &format!("{id}\", alpha=0.5"),
                    &format!("{id}\", alpha=0.75")
                )
            );
            let elapsed = start.elapsed();
            let within = |visits| visits == count;
            assert!(within(visits.get()));
            let mut rescanned = 0;
            let file = &files.values().next().unwrap().1;
            for id in 0..count {
                let (_, (head, _)) = map.component_use(ComponentUsesId(id as u32)).unwrap();
                let seen = nodes(file).find(|node| match node {
                    Node::Use { span, .. } => {
                        rescanned += 1;
                        same_start(*span, head)
                    }
                    _ => false,
                });
                assert!(seen.is_some(), "the old scan must still find the call");
            }
            assert!(
                !within(rescanned),
                "the prefix scan escaped the visit bound"
            );
            eprintln!(
                "{count} calls: {} visits, {rescanned} with prefix scanning, {elapsed:?}",
                visits.get()
            );
        }
    }
}
