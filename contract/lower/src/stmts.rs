//! Action bodies: assignments, commands, `send`, `refresh`, `if`/`else` and
//! `match` (LLP 1017 P2), and `let` (LLP 1035.005.000 D2). A branch is a
//! forward jump over the arm not taken, as the ternary and the inline
//! `match` are in `expr.rs`; a `match` binds a local for its `some` block,
//! and a `let` binds one for the rest of its block, dropped where the
//! block ends. A call is its callee's statements in a block of their own
//! (LLP 1089 D8). Still no loops or recursion; a body always terminates
//! (LLP 1005 §2).

use crate::{expr, LowerError, Lowerer};
use contract_syntax::{Expr, Node, Span, Stmt};
use contract_types::{Ref, Scope, Shapes, Ty};
use exact_plan::asm::Asm;
use exact_plan::{ActionsId, Opcode};
use std::collections::BTreeSet;

const EFFECTS: &str = "@local/effects";

impl Lowerer<'_> {
    pub(crate) fn action_body(
        &mut self,
        action: ActionsId,
        body: &[Stmt],
        scope: &Scope,
    ) -> Result<(), LowerError> {
        let first_write = self.sites.as_ref().map_or(0, |sites| sites.writes.len());
        if let Some(origin) = &mut self.origin {
            origin.set_action(action);
        }
        let mut asm = Asm::new();
        self.block(action, &mut asm, body, scope, &mut 0, 0)?;
        let code = self.b.code(asm);
        if let Some(sites) = &mut self.sites {
            // The runtime identifies a write by its action and instruction offset.
            for (pc, _) in &mut sites.writes[first_write..] {
                *pc |= u64::from(action.0) << 32;
            }
        }
        self.b.set_action_body(action, code);
        Ok(())
    }

    /// The slot a state's or a mutation's name writes.
    pub(crate) fn slot_named(&self, name: &str) -> exact_plan::SlotsId {
        match self
            .slot_names
            .get(name)
            .expect("the type pass resolved it")
        {
            Ok(si) => self.slots[*si],
            Err(mi) => self.mutation_slots[*mi],
        }
    }

    /// Lower a block of statements in `scope`. Each `let` is evaluated once
    /// where it stands and read from the locals stack by the statements
    /// after it; the block drops its locals before control leaves it.
    fn block(
        &mut self,
        action: ActionsId,
        asm: &mut Asm,
        stmts: &[Stmt],
        scope: &Scope,
        locals: &mut u16,
        arguments: usize,
    ) -> Result<(), LowerError> {
        let mut scope = scope.clone();
        let mut bound = 0;
        for (i, stmt) in stmts.iter().enumerate() {
            if let Stmt::Let { name, expr, .. } = stmt {
                // Expanded calls start with a let for each capture and argument.
                // Collection write sites address those locals outside the plan.
                if i < arguments && self.origin.is_none() {
                    if let Some((source, ty)) = expr::immutable_binding(self, expr, &scope, *locals)
                    {
                        scope.push(vec![(name.clone(), source, ty.clone())]);
                        continue;
                    }
                }
                let ty = expr::compile(self, asm, expr, &scope, locals)?;
                asm.bind_local();
                let at = crate::next_local(locals, expr.span())?;
                scope.push(vec![(name.clone(), Ref::Local(u32::from(at)), ty)]);
                bound += 1;
                continue;
            }
            if let Stmt::Command { args, span, .. } = stmt {
                let shapes = &self.types.shapes;
                if shapes.named_origin_add(*span) && uses_write_id(&stmts[i + 1..], *span, shapes) {
                    self.origin_write(asm, args, *span, &scope, *locals, true)?;
                    let at = crate::next_local(locals, *span)?;
                    scope.push_write_id(*span, u32::from(at));
                    bound += 1;
                    continue;
                }
            }
            self.stmt(action, asm, stmt, &scope, locals)?;
        }
        for _ in 0..bound {
            *locals -= 1;
            asm.drop_local();
        }
        Ok(())
    }

    fn record_host_call(&mut self, action: ActionsId, asm: &Asm, span: Span) {
        if let Some(commands) = self
            .sites
            .as_mut()
            .and_then(|sites| sites.commands.as_mut())
        {
            commands.insert((action, asm.position() as usize), span);
        }
    }

    /// Unit effects share a private receiver. Parallel mode preserves
    /// multiple sends in one turn, even to the same operation.
    pub(crate) fn local_write(&mut self, body: &[Stmt], writes: &mut Vec<exact_plan::SlotsId>) {
        let plan = self.b.plan();
        if !plan.modules.iter().any(|m| {
            plan.str(m.package).starts_with("local/")
                && contract_syntax::inline::commands(body, plan.str(plan.source(m.source).name))
        }) {
            return;
        }
        let slot = match plan.mutations.iter().find(|m| plan.str(m.name) == EFFECTS) {
            Some(m) => m.slot,
            None => {
                let unit = self.b.primitive(exact_plan::TypeKind::Unit);
                let ty = self.b.option(unit);
                let init = self.b.constant(&exact_plan::Value::Option(None));
                let slot = self.b.slot(EFFECTS, ty, init);
                let mutation = self.b.mutation(EFFECTS, slot, unit);
                self.b
                    .set_mutation_mode(mutation, exact_plan::MutationMode::Parallel);
                slot
            }
        };
        writes.push(slot);
    }

    fn emit_command(
        &mut self,
        asm: &mut Asm,
        action: ActionsId,
        name: &str,
        argc: usize,
        span: Span,
    ) -> Result<(), LowerError> {
        let argc = arguments(argc, span)?;
        self.record_host_call(action, asm, span);
        let plan = self.b.plan();
        if plan
            .module_named(name)
            .is_some_and(|m| plan.str(m.package).starts_with("local/"))
        {
            let index = plan
                .mutations
                .iter()
                .position(|m| plan.str(m.name) == EFFECTS)
                .expect("the action declared its effect receiver");
            let mutation = exact_plan::MutationsId(index as u32);
            asm.send(mutation, self.b.str(name), argc);
            return Ok(());
        }
        self.sets_locale |= name == "setLocale";
        asm.command(self.b.str(name), argc);
        Ok(())
    }

    fn stmt(
        &mut self,
        action: ActionsId,
        asm: &mut Asm,
        stmt: &Stmt,
        scope: &Scope,
        locals: &mut u16,
    ) -> Result<(), LowerError> {
        let root = self.root;
        match stmt {
            Stmt::Let { .. } => unreachable!("bound by the block"),
            Stmt::Assign { target, expr, span } => {
                let have = expr::compile(self, asm, expr, scope, locals)?;
                if let Some(Ok(si)) = self.slot_names.get(target.as_str()).copied() {
                    let active_ci = self.components.active_component;
                    if let Some(want) = self.types.components[active_ci].slots.get(si) {
                        crate::tagged_enums::coerce_id(asm, &have, want);
                    }
                }
                if let Some(sites) = &mut self.sites {
                    sites.writes.push((u64::from(asm.position()), *span));
                }
                asm.store_slot(self.slot_named(target));
            }
            Stmt::Send {
                target,
                source,
                args,
                span,
                ..
            } => {
                let activity = matches!(
                    source.as_str(),
                    "startActivity" | "updateActivity" | "endActivity"
                );
                let declared_params = self.source_params.get(source.as_str()).cloned();
                let mut types = Vec::new();
                for (i, arg) in args.iter().enumerate() {
                    let ty = expr::compile(self, asm, arg, scope, locals)?;
                    if let Some(want) = declared_params.as_ref().and_then(|ps| ps.get(i)) {
                        crate::tagged_enums::coerce_id(asm, &ty, want);
                    }
                    if activity {
                        let ty = contract_types::activity_option_type(source, i).unwrap_or(ty);
                        types.push(self.ty_id(&ty)?.0.to_string());
                    }
                }
                if activity {
                    let descriptor = self.b.str(&types.join(","));
                    asm.str(descriptor);
                }
                let m = self.mutations[self.mutation_names[target.as_str()]];
                let source = self.b.str(source);
                let count = args.len() + usize::from(activity);
                self.record_host_call(action, asm, *span);
                asm.send(m, source, arguments(count, *span)?);
            }
            Stmt::Refresh { target, .. }
            | Stmt::More { target, .. }
            | Stmt::Retry { target, .. } => {
                let index = root
                    .resources
                    .iter()
                    .position(|r| &r.name == target)
                    .unwrap();
                let r = self.resources[index];
                if matches!(stmt, Stmt::Retry { .. }) && root.resources[index].pages.is_none() {
                    // Emit the ordinary if statement with an empty else arm.
                    let done = asm.label();
                    asm.failed_resource(r)
                        .jump_if_false(done)
                        .refresh(r)
                        .jump(done)
                        .place(done);
                } else {
                    let op = match stmt {
                        Stmt::More { .. } => Opcode::MoreResource,
                        Stmt::Retry { .. } => Opcode::RetryResource,
                        _ => Opcode::Refresh,
                    };
                    asm.op(op, &[exact_plan::asm::Arg::Idx(r.0)]);
                }
            }
            // A call (LLP 1089 D8): its callee's statements, its parameters'
            // `let`s first, as a block of their own, whose locals drop before
            // the next statement. No call opcode: the plan never sees one.
            Stmt::Call { args, body, .. } => {
                self.block(action, asm, body, scope, locals, args.len())?
            }
            // Hosts receive records positionally, so the field names are sent
            // as arguments: `observe(name, Shape(a=x), sev)` becomes
            // `name, sev, "a", x`, and `observeAttributes(Shape(a=x))` becomes `"a", x`.
            Stmt::Command { args, span, .. }
                if self
                    .origin
                    .as_ref()
                    .is_some_and(|origin| origin.has_write(*span)) =>
            {
                self.origin_write(asm, args, *span, scope, *locals, false)?;
            }
            Stmt::Command { name, args, span }
                if name == "observe" || name == "observeAttributes" =>
            {
                let (mut flat, record) = if name == "observe" {
                    let severity = args
                        .get(2)
                        .cloned()
                        .unwrap_or_else(|| Expr::Str("info".into(), args[0].span()));
                    (vec![args[0].clone(), severity], args.get(1))
                } else {
                    (Vec::new(), args.first())
                };
                if let Some(Expr::Call(_, fields, _)) = record {
                    for field in fields {
                        if let Expr::NamedArg(key, value, span) = field {
                            flat.push(Expr::Str(key.clone(), *span));
                            flat.push(value.as_ref().clone());
                        }
                    }
                }
                for arg in &flat {
                    expr::compile_or_none(self, asm, Some(arg), scope, locals)?;
                }
                self.emit_command(asm, action, name, flat.len(), *span)?;
            }
            Stmt::Command { name, args, span } if name == "sendGameMessage" => {
                let [surface, topic, payload, rest @ ..] = args.as_slice() else {
                    return crate::error::err(
                        "lower-game-message",
                        "name a surface, topic and payload",
                        *span,
                    );
                };
                expr::compile(self, asm, surface, scope, locals)?;
                expr::compile(self, asm, topic, scope, locals)?;
                let ty = expr::compile(self, asm, payload, scope, locals)?;
                asm.number(f64::from(self.ty_id(&ty)?.0));
                if let [id] = rest {
                    if expr::compile(self, asm, id, scope, locals)? != Ty::String {
                        return crate::error::err(
                            "lower-game-message",
                            "sendGameMessage request ID must be a string",
                            *span,
                        );
                    }
                }
                asm.command(self.b.str(name), if rest.is_empty() { 4 } else { 5 });
            }
            Stmt::Command { name, args, span } => {
                // Said beside the rest, not in their place: a design's own
                // refusal (an axis declared twice) comes first.
                if name == "setMode" {
                    if let Err(e) = crate::theme::set_mode_args(&self.cx, args, *span) {
                        self.push(e);
                    }
                }
                if name == "share" {
                    share_pictures(&self.root.view, args)?;
                }
                crate::frames::check_command(&self.root.view, name, args)?;
                if name.starts_with("@local/") {
                    crate::native::check_command(
                        self.b.plan(),
                        &self.root.view,
                        name,
                        args,
                        *span,
                    )?;
                }
                let iframe = name == "postMessage"
                    && !matches!(args.get(1), Some(Expr::Str(target, _)) if self.canvas_targets.contains(target));
                let args = expr::command_args(name, args);
                if name == "scrollIntoView" {
                    crate::collection::check_reveal(self.reveal_view, &args)?;
                }
                for arg in &args {
                    expr::compile_or_none(self, asm, *arg, scope, locals)?;
                }
                // An absent iframe must drop, never enter the canvas's pending queue.
                if iframe {
                    expr::compile_or_none(
                        self,
                        asm,
                        Some(&Expr::Str("iframe".into(), *span)),
                        scope,
                        locals,
                    )?;
                }
                self.emit_command(asm, action, name, args.len() + usize::from(iframe), *span)?;
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                expr::compile(self, asm, cond, scope, locals)?;
                let els = asm.label();
                let end = asm.label();
                asm.jump_if_false(els);
                self.block(action, asm, then, scope, locals, 0)?;
                asm.jump(end);
                asm.place(els);
                self.block(action, asm, otherwise, scope, locals, 0)?;
                asm.place(end);
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                let bound_ty = match expr::compile(self, asm, subject, scope, locals)? {
                    Ty::Option(t) => *t,
                    _ => Ty::Unknown,
                };
                let is_none = asm.label();
                let end = asm.label();
                asm.jump_if_none(is_none);
                asm.simple(Opcode::Unwrap);
                asm.bind_local();
                let index = crate::next_local(locals, subject.span())?;
                let mut inner = scope.clone();
                inner.push(vec![(
                    some.0.clone(),
                    Ref::Local(u32::from(index)),
                    bound_ty,
                )]);
                self.block(action, asm, &some.1, &inner, locals, 0)?;
                *locals -= 1;
                asm.drop_local();
                asm.jump(end);
                asm.place(is_none);
                asm.simple(Opcode::Pop);
                self.block(action, asm, none, scope, locals, 0)?;
                asm.place(end);
            }
            Stmt::MatchArms {
                subject,
                outcome,
                arms,
                span,
            } => {
                let kind = crate::match_view::classify_subject(
                    self,
                    subject,
                    outcome.as_deref(),
                    scope,
                    *span,
                )?;
                let subj_local = if outcome.is_none() {
                    expr::compile(self, asm, subject, scope, locals)?;
                    asm.bind_local();
                    Some(crate::next_local(locals, subject.span())?)
                } else {
                    None
                };
                let end = asm.label();
                for (idx, arm) in arms.iter().enumerate() {
                    let is_last = idx + 1 == arms.len();
                    let next = asm.label();
                    if !is_last {
                        crate::match_view::emit_pattern_cond(
                            self,
                            asm,
                            &kind,
                            &arm.pattern,
                            scope,
                            locals,
                            &mut |_, asm, _, _| {
                                if let Some(slot) = subj_local {
                                    asm.load_local(slot);
                                }
                                Ok(())
                            },
                        )?;
                        asm.jump_if_false(next);
                    }
                    let bindings = crate::match_view::resolve_arm_bindings(
                        self,
                        &kind,
                        &arm.pattern,
                        arm.span,
                    )?;
                    let mut inner = scope.clone();
                    let mut bound_count = 0u16;
                    let mut bound_entries = Vec::new();
                    for (bname, bty, source) in bindings {
                        crate::match_view::emit_arm_binding_value(
                            self,
                            asm,
                            &source,
                            &bty,
                            scope,
                            locals,
                            &mut |_, asm, _, _| {
                                if let Some(slot) = subj_local {
                                    asm.load_local(slot);
                                }
                                Ok(())
                            },
                        )?;
                        asm.bind_local();
                        let slot_idx = crate::next_local(locals, arm.span)?;
                        bound_count += 1;
                        bound_entries.push((bname, Ref::Local(u32::from(slot_idx)), bty));
                    }
                    if !bound_entries.is_empty() {
                        inner.push(bound_entries);
                    }
                    self.block(action, asm, &arm.body, &inner, locals, 0)?;
                    for _ in 0..bound_count {
                        *locals -= 1;
                        asm.drop_local();
                    }
                    if !is_last {
                        asm.jump(end);
                        asm.place(next);
                    }
                }
                asm.place(end);
                if subj_local.is_some() {
                    *locals -= 1;
                    asm.drop_local();
                }
            }
        }
        Ok(())
    }
}

/// `share(files=["#id"])` (LLP 1125 D12): a literal `#id` that no element of
/// the whole expanded view carries is refused here. Where some element's id
/// is computed, or a node is not expanded or draws elements of its own
/// (Markdown's headings), any id may exist, and the runner refuses a
/// missing one into the journal when the share runs.
fn share_pictures(view: &[Node], args: &[Expr]) -> Result<(), LowerError> {
    let wanted: Vec<(&str, Span)> = args
        .iter()
        .filter_map(|a| match a {
            Expr::NamedArg(n, value, _) if n == "files" => match value.as_ref() {
                Expr::List(items, _) => Some(items),
                _ => None,
            },
            _ => None,
        })
        .flatten()
        .filter_map(|item| match item {
            Expr::Str(s, at) => s.strip_prefix('#').map(|id| (id, *at)),
            _ => None,
        })
        .collect();
    if wanted.is_empty() {
        return Ok(());
    }
    let mut ids = BTreeSet::new();
    let mut stack: Vec<&Node> = view.iter().collect();
    while let Some(node) = stack.pop() {
        match node {
            Node::Element {
                tag,
                attrs,
                children,
                ..
            } => {
                if tag == "markdown" {
                    return Ok(());
                }
                match attrs
                    .iter()
                    .rev()
                    .find(|a| a.name == "id")
                    .map(|a| &a.value)
                {
                    Some(Expr::Str(id, _)) => {
                        ids.insert(id.as_str());
                    }
                    Some(_) => return Ok(()),
                    None => {}
                }
                stack.extend(children);
            }
            Node::When {
                then, otherwise, ..
            } => stack.extend(then.iter().chain(otherwise)),
            Node::Each { body, .. } => stack.extend(body),
            Node::Match { some, none, .. } => stack.extend(some.1.iter().chain(none)),
            Node::MatchArms { arms, .. } => {
                for arm in arms {
                    stack.extend(&arm.body);
                }
            }
            Node::Let { body, .. } | Node::WithStyle { body, .. } | Node::Section { body, .. } => {
                stack.extend(body)
            }
            Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
            Node::Use { .. } | Node::Children { .. } => return Ok(()),
        }
    }
    match wanted.into_iter().find(|(id, _)| !ids.contains(id)) {
        Some((id, at)) => crate::err(
            "lower-share-picture",
            format!("`files=[\"#{id}\"]` names no element: nothing in the view has `id=\"{id}\"`, so there is no element to draw. Give the element to share `id=\"{id}\"`"),
            at,
        ),
        None => Ok(()),
    }
}

pub(crate) fn canvas_targets(nodes: &[Node]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for node in Node::walk(nodes) {
        let Node::Element { tag, attrs, .. } = node else {
            continue;
        };
        if tag == "canvas" {
            for a in attrs.iter().filter(|a| a.name == "surface") {
                if let Expr::Ident(name, _) | Expr::Call(name, _, _) = &a.value {
                    out.insert(name.clone());
                }
            }
        }
    }
    out
}

/// Whether `stmts` reads the id of this write, including inside
/// nested branches and inlined action calls.
fn uses_write_id(stmts: &[Stmt], site: Span, shapes: &Shapes) -> bool {
    let expr_uses = |expr: &Expr| {
        expr.walk()
            .any(|node| shapes.write_id_site(node) == Some(site))
    };
    stmts.iter().any(|stmt| match stmt {
        Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => expr_uses(expr),
        Stmt::Command { args, .. } | Stmt::Send { args, .. } => args.iter().any(expr_uses),
        Stmt::Call { args, body, .. } => {
            args.iter().any(expr_uses) || uses_write_id(body, site, shapes)
        }
        Stmt::If {
            cond,
            then,
            otherwise,
            ..
        } => {
            expr_uses(cond)
                || uses_write_id(then, site, shapes)
                || uses_write_id(otherwise, site, shapes)
        }
        Stmt::Match {
            subject,
            some,
            none,
            ..
        } => {
            expr_uses(subject)
                || uses_write_id(&some.1, site, shapes)
                || uses_write_id(none, site, shapes)
        }
        Stmt::MatchArms {
            subject,
            outcome,
            arms,
            ..
        } => {
            expr_uses(subject)
                || outcome
                    .as_ref()
                    .and_then(|o| o.gate.as_deref())
                    .is_some_and(expr_uses)
                || arms
                    .iter()
                    .any(|arm| uses_write_id(&arm.body, site, shapes))
        }
        Stmt::Refresh { .. } | Stmt::More { .. } | Stmt::Retry { .. } => false,
    })
}

/// A send's or command's argument count as its operand, refused at `span`.
fn arguments(count: usize, span: Span) -> Result<u16, LowerError> {
    crate::operand(count, span, |most| {
        format!("this passes {count} arguments, past the {most} one instruction carries: pass a record or a list instead")
    })
}
