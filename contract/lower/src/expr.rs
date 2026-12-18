//! Expression codegen: one assembler, every construct. Each construct
//! returns the type of the value it leaves, built from the checked types of
//! the names it reads, so no expression is inferred again while lowering
//! (a re-inference at every node made deep expressions quadratic).

use crate::{err, LowerError, Lowerer};
use contract_syntax::{BinOp, Expr, Span, TemplatePart, UnOp};
use contract_types::{Ref, Scope, Ty};
use exact_plan::asm::Asm;
use exact_plan::{Opcode, Stdlib};

pub(crate) struct LocalScope<'a> {
    pub(crate) scope: &'a Scope,
    pub(crate) locals: &'a mut u16,
}

struct ValueScope<'a>(&'a Scope, &'a mut u16, bool);

/// A host command's arguments in the order its hosts read them. `share`'s
/// are named (LLP 1069.003 D1) and lower as `(title, text, url, files)`,
/// `None` for an absent one, so the plan's `Command` op stays positional.
pub fn command_args<'e>(name: &str, args: &'e [Expr]) -> Vec<Option<&'e Expr>> {
    let named = |want: &str| {
        args.iter().find_map(|a| match a {
            Expr::NamedArg(n, value, _) if n == want => Some(value.as_ref()),
            _ => None,
        })
    };
    // @ref LLP 1070.000 §1: the list, the key, then the options in a fixed
    // order, `none` where the author left the web's default: six, the
    // runner's own. An element's  is four, the id and the
    // options, which the runner leaves to its host.
    if name == "scrollIntoView" {
        let mut out: Vec<_> = args
            .iter()
            .filter(|a| !matches!(a, Expr::NamedArg(..)))
            .map(Some)
            .collect();
        let element = out.len() == 1;
        out.extend(["block", "inline", "behavior"].map(named));
        if !element {
            out.push(named("row"));
            out.push(named("offset"));
        }
        return out;
    }
    // @ref LLP 1212.000 D3 — `openWindow(location[, reuse=bool])` lowers as `(url, reuse_or_none)`.
    if name == "openWindow" {
        let url = args.iter().find(|a| !matches!(a, Expr::NamedArg(..)));
        return vec![url, named("reuse")];
    }
    // @ref LLP 1020.002 D3 — a frame's `reload(id, ignoreCache=)`: the id,
    // then the flag (`none` for a plain reload). Bare `reload()` stays empty.
    if name == "reload" && !args.is_empty() {
        return vec![args.first(), named("ignoreCache")];
    }
    // @ref LLP 1020.002 D7 — the id, the `app:/` path, then the clip (`none`
    // for the whole viewport).
    if name == "captureScreenshot" {
        let mut positional = args.iter().filter(|a| !matches!(a, Expr::NamedArg(..)));
        return vec![positional.next(), positional.next(), named("clip")];
    }
    // @ref LLP 1042 §9.1 — the image, then Exact's window and how it opens:
    // `(id, presentation, title, width, height)`, `none` for an absent one.
    // A plain request stays `(id)`.
    if name == "requestPictureInPicture" && args.iter().any(|a| matches!(a, Expr::NamedArg(..))) {
        let id = args.iter().find(|a| !matches!(a, Expr::NamedArg(..)));
        return std::iter::once(id)
            .chain(["presentation", "title", "width", "height"].map(named))
            .collect();
    }
    if matches!(name, "showPopover" | "togglePopover") {
        return vec![args.first(), named("source")];
    }
    // `saveFile(id, text=, suggestedName=)` lowers as `(id, none,
    // suggestedName, text)`: four, where the copy of a file is three.
    if name == "saveFile" && args.iter().any(|a| matches!(a, Expr::NamedArg(..))) {
        return vec![args.first(), None, named("suggestedName"), named("text")];
    }
    // @ref LLP 1096 D2, LLP 1125 D10 — the sound first, then `at`, `gain`,
    // `group`, `playbackRate` and `pan`, `none` where the author left the
    // default (now, 1, no group, 1, centred).
    if name == "playSound" {
        let src = args.iter().find(|a| !matches!(a, Expr::NamedArg(..)));
        return std::iter::once(src)
            .chain(["at", "gain", "group", "playbackRate", "pan"].map(named))
            .collect();
    }
    // @ref LLP 1125 D7 — the output and the data, then `at` (`none` for now).
    if name == "sendMIDI" {
        let mut positional = args.iter().filter(|a| !matches!(a, Expr::NamedArg(..)));
        return vec![positional.next(), positional.next(), named("at")];
    }
    // The Web Share API's members, `stopSounds`' group and `setSounds`'
    // options, in a fixed order, `none` where the author gave none.
    let order: &[&str] = match name {
        "share" => &["title", "text", "url", "files"],
        "stopSounds" => &["group"],
        "setSounds" => &["group", "gain", "playbackRate", "pan", "ramp"],
        _ => return args.iter().map(Some).collect(),
    };
    order
        .iter()
        .map(|want| {
            args.iter().find_map(|a| match a {
                Expr::NamedArg(n, value, _) if n == want => Some(value.as_ref()),
                _ => None,
            })
        })
        .collect()
}

/// [`compile`] an argument, or push `none` for an absent one.
pub(crate) fn compile_or_none(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    e: Option<&Expr>,
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ty, LowerError> {
    match e {
        Some(e) => compile(l, asm, e, scope, locals),
        None => {
            asm.simple(Opcode::None);
            Ok(Ty::Option(Box::new(Ty::String)))
        }
    }
}

/// Emit `e` onto `asm` in `scope` and return its type. `locals` counts
/// inline-`match` bindings in force, so nested ones index the VM's locals
/// stack correctly.
pub(crate) fn compile(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    e: &Expr,
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ty, LowerError> {
    compile_value(l, asm, e, scope, locals, false)
}

/// Motion tokens belong to returned values. Conditions, match subjects and
/// arguments are ordinary expressions, even inside a motion shorthand.
pub(crate) fn compile_value(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    e: &Expr,
    scope: &Scope,
    locals: &mut u16,
    motion: bool,
) -> Result<Ty, LowerError> {
    if let Some(ty) = prepare_value(l, asm, e, scope)? {
        return Ok(ty);
    }
    emit(l, asm, e, scope, locals, motion)
}

// Charge every expression, including an argument that can reuse a local.
// A shared read already leaves its value on the operand stack.
fn prepare_value(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    e: &Expr,
    scope: &Scope,
) -> Result<Option<Ty>, LowerError> {
    if l.fn_budget.depth > 0 {
        if l.fn_budget.steps >= MAX_FN_STEPS {
            return err(
                "lower-fn-size",
                format!(
                    "`fn` expansion exceeded {MAX_FN_STEPS} steps: each `fn` call expands inline; move shared work into a `derive`"
                ),
                e.span(),
            );
        }
        l.fn_budget.steps += 1;
    }
    if !scope.in_action() {
        if let Some((row, ty)) = l.shared_expression(e, scope)? {
            asm.load_derive(row);
            return Ok(Some(ty));
        }
    }
    Ok(None)
}

/// Bounds inline `fn` expansion: its depth, and the calls expanded and
/// expressions emitted for one call outside every `fn` body. A body that
/// calls another `fn` several times expands each call, so without a bound a
/// chain of such `fn`s grows exponentially in its length.
#[derive(Default)]
pub(crate) struct FnBudget {
    depth: u32,
    expansions: u32,
    steps: u32,
    ternary_types: std::collections::HashMap<*const Expr, Option<Ty>>,
}

const MAX_FN_DEPTH: u32 = 32;
const MAX_FN_EXPANSIONS: u32 = 4096;
const MAX_FN_STEPS: u32 = 32_768;

// A shared read can compile its own body. Reserve the emitter's frame only
// once the expression will be emitted here.
#[inline(never)]
fn emit(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    e: &Expr,
    scope: &Scope,
    locals: &mut u16,
    motion: bool,
) -> Result<Ty, LowerError> {
    // A shared helper may also supply plain text. Substitute at the literal
    // of this expansion only, without copying or walking the whole function.
    let timed = if motion && l.fn_budget.depth > 0 {
        crate::motion::helper_literal(e, crate::theme::motion_tokens(&l.cx))
    } else {
        None
    };
    let e = timed.as_ref().unwrap_or(e);
    Ok(match e {
        Expr::Number(n, _) => {
            asm.number(*n);
            Ty::Number
        }
        Expr::Str(s, _) => {
            let id = l.b.str(s);
            asm.str(id);
            Ty::String
        }
        Expr::Bool(b, _) => {
            asm.bool(*b);
            Ty::Bool
        }
        Expr::NamedArg(_, _, span) => {
            return err(
                "lower-named-argument",
                "named arguments go to a component use, a shape's call (`Row(title=…)`), `empty(…)`, `t(…)`, a canvas `surface=` binding and `share`, `scrollIntoView`; another call's arguments are positional",
                *span,
            )
        }
        Expr::None(_) => {
            asm.simple(Opcode::None);
            Ty::Option(Box::new(Ty::Unknown))
        }
        // `[a, b]` (LLP 1088 §9.1): the items, then `List n`.
        Expr::List(items, span) => {
            let mut item = Ty::Unknown;
            for x in items {
                let t = compile(l, asm, x, scope, locals)?;
                item = item.unify(&t).unwrap_or(Ty::Unknown);
            }
            asm.list(members(items.len(), *span)?);
            Ty::List(Box::new(item))
        }
        Expr::Some(inner, _) => {
            let t = compile(l, asm, inner, scope, locals)?;
            asm.simple(Opcode::Some);
            Ty::Option(Box::new(t))
        }
        Expr::Template(parts, _) => compile_template(l, asm, parts, scope, locals)?,
        Expr::Ident(name, span) => match scope.lookup(name) {
            Some((Ref::Slot(i), t)) => {
                asm.load_slot(l.slots[i as usize]);
                t.clone()
            }
            Some((Ref::Derive(i), t)) => {
                asm.load_derive(l.derives[i as usize]);
                t.clone()
            }
            Some((Ref::Resource(i), t)) => {
                asm.load_resource(l.resources[i as usize]);
                t.clone()
            }
            Some((Ref::Mutation(i), t)) => {
                asm.load_slot(l.mutation_slots[i as usize]);
                t.clone()
            }
            Some((Ref::Param(i), t)) => {
                asm.load_param(crate::operand(i as usize, *span, |most| {
                    format!("`{name}` is parameter {i}, past the {most} an instruction reads: give the action fewer parameters, or pass a record")
                })?);
                t.clone()
            }
            Some((Ref::Item(d), t)) => {
                asm.load_item(d as u16);
                t.clone()
            }
            Some((Ref::Index(d), t)) => {
                asm.load_index(d as u16);
                t.clone()
            }
            Some((Ref::Bound(d), t)) => {
                asm.load_bound(d as u16);
                t.clone()
            }
            Some((Ref::Local(i), t)) => {
                asm.load_local(i as u16);
                t.clone()
            }
            Some((Ref::Prop(i), t)) => match l.components.active_props.get(i as usize).copied().flatten() {
                Some(id) => {
                    asm.load_derive(id);
                    t.clone()
                }
                None => {
                    return err(
                        "lower-prop-in-root",
                        format!("`{name}` is a prop; props are inlined away"),
                        *span,
                    )
                }
            },
            Some((Ref::Action(_), _)) => {
                return err(
                    "lower-action-as-value",
                    format!("`{name}` is an action, not a value"),
                    *span,
                )
            }
            None => {
                if l.types.shapes.static_data.contains_key(name) {
                    l.emit_static_data_ref(asm, name, *span)?
                } else {
                    return err(
                        "lower-unknown-name",
                        format!("unknown name `{name}`"),
                        *span,
                    );
                }
            }
        },
        Expr::Member(obj, field, span) => {
            if let Some(site) = l.types.shapes.write_id_site(e) {
                let Some(local) = scope.write_id(site) else {
                    return err(
                        "lower-unknown-name",
                        "read a write result's `id` after a named origin `add` in the same action block",
                        obj.span(),
                    );
                };
                asm.load_local(local as u16);
                return Ok(Ty::String);
            }
            let t = compile(l, asm, obj, scope, locals)?;
            if field == "detail" && matches!(&t, Ty::Record(shape) if shape == "MouseEvent") {
                if let Some(sites) = &mut l.sites {
                    sites.mouse_detail.get_or_insert(*span);
                }
            }
            let Some((index, ty)) = l.types.shapes.member(&t, field) else {
                let Ty::Record(shape) = t else {
                    return err("lower-not-a-record", format!("`{t}` has no fields"), *span);
                };
                return err(
                    "lower-unknown-field",
                    format!("`{shape}` has no field `{field}`"),
                    *span,
                );
            };
            let ty = ty.clone();
            asm.field(field_operand(index, field, *span)?);
            ty
        }
        Expr::Call(name, args, span) => return compile_call(l, asm, name, args, *span, ValueScope(scope, locals, motion)),
        Expr::RecordUpdate { base, fields, span } => {
            return compile_record_update(l, asm, base, fields, *span, scope, locals)
        }
        Expr::Unary(op, inner, _) => {
            compile(l, asm, inner, scope, locals)?;
            match op {
                UnOp::Neg => {
                    asm.simple(Opcode::Neg);
                    Ty::Number
                }
                UnOp::Not => {
                    asm.simple(Opcode::Not);
                    Ty::Bool
                }
            }
        }
        Expr::Binary(op, a, b, _) => compile_binary(l, asm, *op, a, b, ValueScope(scope, locals, motion))?,
        Expr::Ternary(c, a, b, _) => {
            compile_ternary(l, asm, e, c, a, b, ValueScope(scope, locals, motion))?
        }
        Expr::ParseId {
            entity,
            carrier,
            expr,
            ..
        } => {
            compile(l, asm, expr, scope, locals)?;
            Ty::Id(entity.clone(), *carrier)
        }
        Expr::EnumVariant {
            enum_name,
            variant,
            args,
            span,
        } => crate::tagged_enums::compile_variant(
            l, asm, enum_name, variant, args, *span, LocalScope { scope, locals },
        )?,
        Expr::EnumMatch {
            subject,
            outcome,
            arms,
            span,
        } => crate::tagged_enums::compile_match(
            l,
            asm,
            e,
            subject,
            outcome.as_deref(),
            arms,
            *span,
            LocalScope { scope, locals },
        )?,
        Expr::Hole(span) => {
            return err(
                "lower-typed-hole",
                "typed hole `?` cannot be lowered into a plan (`P13`)",
                *span,
            )
        }
        Expr::OutcomeIs { span, .. } => {
            return err(
                "lower-unexpanded-outcome",
                "`is` outcome test survived into lowering (`P13`)",
                *span,
            )
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => compile_opt_match(l, asm, subject, var, some, none, ValueScope(scope, locals, motion))?,
        Expr::Let {
            name, value, body, ..
        } => compile_let(l, asm, name, value, body, ValueScope(scope, locals, motion))?,
        Expr::Typed(value, ty, span) => {
            let t = compile_value(l, asm, value, scope, locals, motion)?;
            contract_types::ascribe(&t, value, ty, &l.types.shapes, *span, scope).map_err(|e| LowerError {
                id: e.id,
                message: e.message,
                span: e.span,
            })?
        }
        Expr::Arrow { span, .. } => {
            return err(
                "lower-arrow-position",
                "an arrow function is only the argument of `xs.map(…)` or `xs.filter(…)`",
                *span,
            )
        }
    })
}

// Keep `compile`'s stack frame small for deeply nested expression trees in debug builds.
#[inline(never)]
fn compile_template(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    parts: &[TemplatePart],
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ty, LowerError> {
    // Expanded component props can leave a wholly literal template. Use
    // the evaluator's number spelling so it links as the same static text.
    if parts.iter().all(|part| match part {
        TemplatePart::Text(_) | TemplatePart::Expr(Expr::Str(..)) => true,
        TemplatePart::Expr(Expr::Number(n, _)) => n.is_finite(),
        _ => false,
    }) {
        let mut text = String::new();
        for part in parts {
            match part {
                TemplatePart::Text(s) | TemplatePart::Expr(Expr::Str(s, _)) => text.push_str(s),
                TemplatePart::Expr(Expr::Number(n, _)) => exact_num::push_js(*n, &mut text),
                _ => unreachable!(),
            }
        }
        asm.str(l.b.str(&text));
        return Ok(Ty::String);
    }
    let mut first = true;
    for p in parts {
        match p {
            TemplatePart::Text(t) => {
                let id = l.b.str(t);
                asm.str(id);
            }
            TemplatePart::Expr(x) => {
                if !compile(l, asm, x, scope, locals)?.is_string() {
                    asm.call(Stdlib::ToString);
                }
            }
        }
        if !first {
            asm.simple(Opcode::Concat);
        }
        first = false;
    }
    if parts.is_empty() {
        let id = l.b.str("");
        asm.str(id);
    }
    Ok(Ty::String)
}

pub(crate) fn immutable_binding<'a>(
    l: &Lowerer<'_>,
    arg: &Expr,
    scope: &'a Scope,
    locals: u16,
) -> Option<(Ref, &'a Ty)> {
    let Expr::Ident(name, _) = arg else {
        return None;
    };
    let binding = scope.lookup(name)?;
    match binding.0 {
        Ref::Param(i) if l.origin.is_none() && u16::try_from(i).is_ok() => Some(binding),
        Ref::Local(i) if i < u32::from(locals) => Some(binding),
        _ => None,
    }
}

fn argument_local(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    arg: &Expr,
    want: &Ty,
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ref, LowerError> {
    let have = if let Some(ty) = prepare_value(l, asm, arg, scope)? {
        ty
    } else {
        // Reading a slot or changing an ID carrier still needs a binding.
        if let Some((source, ty)) = immutable_binding(l, arg, scope, *locals) {
            if ty == want {
                return Ok(source);
            }
        }
        emit(l, asm, arg, scope, locals, false)?
    };
    crate::tagged_enums::coerce_id(asm, &have, want);
    asm.bind_local();
    let i = crate::next_local(locals, arg.span())?;
    Ok(Ref::Local(u32::from(i)))
}

// Calls keep their argument and diagnostic temporaries off other expression frames.
#[inline(never)]
fn compile_call(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    name: &str,
    args: &[Expr],
    span: contract_syntax::Span,
    ValueScope(scope, locals, motion): ValueScope<'_>,
) -> Result<Ty, LowerError> {
    if let (contract_syntax::COMPOSITE_KEY, [first, second]) = (name, args) {
        let colon = l.b.str(":");
        let fields = [first, second];
        exact_plan::collection::composite_key(asm, colon, |asm, part| {
            Ok(compile(l, asm, fields[part], scope, locals)? == Ty::String)
        })?;
        return Ok(Ty::String);
    }
    if name == "formatId" && !l.fns.contains_key(name) {
        return crate::tagged_enums::compile_format_id(l, asm, args, span, scope, locals);
    }
    if name == "path" && !l.fns.contains_key(name) {
        return l.compile_path(asm, args, span, scope, locals);
    }
    if !l.fns.contains_key(name) && contract_types::strings::is_text_call(name, scope) {
        return l.text_call(asm, args, span, scope, locals);
    }
    if let Some(ty) = l.origin_status(asm, name, args, scope) {
        return Ok(ty);
    }
    if name == "failed" || name == "failure" {
        let [Expr::Ident(target, _)] = args else {
            return err(
                "lower-failed",
                format!("`{name}(x)` names one resource"),
                span,
            );
        };
        match scope.lookup(target) {
            Some((Ref::Resource(i), _)) => {
                let r = l.resources[i as usize];
                if name == "failed" {
                    asm.failed_resource(r);
                } else {
                    asm.failure_resource(r);
                }
            }
            Some((Ref::Mutation(i), _)) => {
                let m = l.mutations[i as usize];
                if name == "failed" {
                    asm.failed_mutation(m);
                } else {
                    asm.failure_mutation(m);
                }
            }
            _ => {
                return err(
                    "lower-failed",
                    format!("`{target}` is not a resource or mutation"),
                    span,
                )
            }
        }
        if name == "failed" {
            return Ok(Ty::Bool);
        }
        return Ok(Ty::Option(Box::new(Ty::Record("Failure".into()))));
    }
    if let Some(op) = contract_types::page_status(name) {
        let [Expr::Ident(target, _)] = args else {
            return err("lower-pages-status", "name one paginated resource", span);
        };
        let Some((Ref::Resource(i), _)) = scope.lookup(target) else {
            return err("lower-pages-status", "name a paginated resource", span);
        };
        asm.op(op, &[exact_plan::asm::Arg::Idx(l.resources[i as usize].0)]);
        return Ok(if op == Opcode::FailureMoreResource {
            Ty::Option(Box::new(Ty::Record("Failure".into())))
        } else {
            Ty::Bool
        });
    }
    if name == "current" {
        // Typed already: one name, a resource (LLP 1161.001 D2).
        let [Expr::Ident(target, _)] = args else {
            return err("lower-current", "`current(x)` names one resource", span);
        };
        let Some((Ref::Resource(i), _)) = scope.lookup(target) else {
            return err(
                "lower-current",
                format!("`{target}` is not a resource"),
                span,
            );
        };
        asm.current_resource(l.resources[i as usize]);
        return Ok(Ty::Bool);
    }
    if name == "pending" {
        // Typed already: one name, a resource or a mutation.
        let Some(Expr::Ident(target, _)) = args.first() else {
            return err(
                "lower-pending",
                "`pending(x)` names one resource or mutation",
                span,
            );
        };
        match scope.lookup(target) {
            Some((Ref::Resource(i), _)) => asm.pending_resource(l.resources[i as usize]),
            Some((Ref::Mutation(i), _)) => asm.pending_mutation(l.mutations[i as usize]),
            _ => {
                return err(
                    "lower-pending",
                    format!("`{target}` is not a resource or a mutation"),
                    span,
                )
            }
        };
        return Ok(Ty::Bool);
    }
    if contract_types::records::is_record_call(name, &l.types.shapes) {
        return record(l, asm, name, args, scope, locals);
    }
    if let Some((f, shared)) = l.fns.get(name).copied() {
        // Expand in a scope containing only the parameters (LLP 1017 P5).
        if l.fn_budget.depth > MAX_FN_DEPTH {
            return err(
                "lower-fn-depth",
                format!("`{name}` expands too deeply"),
                span,
            );
        }
        let base = *locals;
        let param_tys = l.types.shapes.fns[name].0.clone();
        let mut params = Vec::with_capacity(f.params.len());
        for ((param, arg), want) in f.params.iter().zip(args).zip(param_tys) {
            let local = argument_local(l, asm, arg, &want, scope, locals)?;
            params.push((param.name.clone(), local, want));
        }
        if l.fn_budget.depth == 0 {
            l.fn_budget.expansions = 0;
            l.fn_budget.steps = 0;
        }
        if l.fn_budget.expansions >= MAX_FN_EXPANSIONS {
            return err(
                "lower-fn-size",
                format!(
                    "`{name}` expands past {MAX_FN_EXPANSIONS} calls: each `fn` call expands inline; move shared work into a `derive`"
                ),
                span,
            );
        }
        l.fn_budget.expansions += 1;
        let mut inner = Scope::default();
        inner.push(params);
        l.fn_budget.depth += 1;
        let body = compile_value(l, asm, shared, &inner, locals, motion);
        l.fn_budget.depth -= 1;
        body?;
        while *locals > base {
            *locals -= 1;
            asm.drop_local();
        }
        return Ok(l.types.shapes.fns[name].1.clone());
    }
    if let (Some(f @ (Stdlib::Map | Stdlib::Filter)), [list, callback]) =
        (Stdlib::from_name(name), args)
    {
        return callback_call(l, asm, f, list, callback, scope, locals);
    }
    if let (Some(Stdlib::SortBy), [list, callback, rest @ ..]) = (Stdlib::from_name(name), args) {
        return sort_by(l, asm, list, callback, rest, scope, locals);
    }
    let Some(f) = Stdlib::from_name(name) else {
        return err(
            "lower-unknown-function",
            format!("`{name}` is not in the stdlib roster"),
            span,
        );
    };
    // `x.length` of a record reads its `length` field, as the checker
    // resolved it (contract_types `infer_length`).
    if let (Stdlib::Length, [obj]) = (f, args) {
        let t = compile(l, asm, obj, scope, locals)?;
        if let Ty::Record(shape) = &t {
            let Some((index, ty)) = l.types.shapes.field(shape, "length") else {
                return err(
                    "lower-unknown-field",
                    format!("`{shape}` has no field `length`"),
                    span,
                );
            };
            let ty = ty.clone();
            asm.field(field_operand(index, "length", span)?);
            return Ok(ty);
        }
        asm.call(f);
        return Ok(Ty::Number);
    }
    let mut given = Vec::with_capacity(args.len());
    for a in args {
        given.push(compile(l, asm, a, scope, locals)?);
    }
    // The defaults of trailing optional parameters the call omitted
    // (LLP 1088 D2): the plan's call always carries the full arity.
    for &d in f.omitted(args.len()) {
        match d {
            exact_plan::StdlibDefault::Number(n) => {
                asm.number(n);
            }
            exact_plan::StdlibDefault::Str(s) => {
                let id = l.b.str(s);
                asm.str(id);
            }
        }
    }
    if f.localized() {
        l.push_format_locale(asm)?;
    }
    asm.call(f);
    Ok(match (f, given.first(), given.get(1)) {
        // `first(T[])` is `option<T>` (LLP 1054.000 C4).
        (Stdlib::First | Stdlib::At, Some(Ty::List(item) | Ty::BoundedList(item, _)), _) => {
            Ty::Option(item.clone())
        }
        // A list's own type, or text's (LLP 1088 §9.1).
        (Stdlib::Concat, Some(a), Some(b)) => {
            concat_type(a, b, l.types.shapes.tracks_list_maxima())
        }
        (Stdlib::Slice, Some(Ty::Enum(_)), _) => Ty::String,
        (Stdlib::Slice, Some(t @ (Ty::String | Ty::List(_) | Ty::BoundedList(_, _))), _) => {
            t.clone()
        }
        (Stdlib::Flat, Some(t), _) => t.flattened().unwrap_or(Ty::Unknown),
        (Stdlib::Concat | Stdlib::Slice | Stdlib::Flat, ..) => Ty::Unknown,
        _ => Ty::from_roster(f.returns()),
    })
}

#[inline(never)]
fn compile_binary(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    op: BinOp,
    a: &Expr,
    b: &Expr,
    ValueScope(scope, locals, motion): ValueScope<'_>,
) -> Result<Ty, LowerError> {
    match op {
        BinOp::And | BinOp::Or => {
            // Short-circuit: evaluate `a`; if it decides, keep it.
            compile(l, asm, a, scope, locals)?;
            let end = asm.label();
            let other = asm.label();
            // Stack: [a]. Duplicate by re-evaluating is wrong (effects are none, but cost);
            // instead branch on a copy via BindLocal/LoadLocal.
            asm.bind_local();
            asm.load_local(*locals);
            if op == BinOp::And {
                asm.jump_if_false(other);
            } else {
                asm.simple(Opcode::Not);
                asm.jump_if_false(other);
            }
            asm.drop_local();
            compile(l, asm, b, scope, locals)?;
            asm.jump(end);
            asm.place(other);
            asm.load_local(*locals);
            asm.drop_local();
            asm.place(end);
            Ok(Ty::Bool)
        }
        _ => {
            let ta = compile_value(l, asm, a, scope, locals, motion && op == BinOp::Add)?;
            let cross_a_to_str = matches!(op, BinOp::Eq | BinOp::Ne)
                && matches!(ta, Ty::Id(_, contract_syntax::IdCarrier::Number))
                && matches!(
                    contract_types::infer(b, scope, &l.types.shapes),
                    Ok(Ty::Id(_, contract_syntax::IdCarrier::String))
                );
            if cross_a_to_str {
                asm.call(Stdlib::ToString);
            }
            let tb = compile_value(l, asm, b, scope, locals, motion && op == BinOp::Add)?;
            if matches!(op, BinOp::Eq | BinOp::Ne)
                && matches!(ta, Ty::Id(_, contract_syntax::IdCarrier::String))
                && matches!(tb, Ty::Id(_, contract_syntax::IdCarrier::Number))
            {
                asm.call(Stdlib::ToString);
            }
            asm.simple(match op {
                BinOp::Add if ta.is_string() => Opcode::Concat,
                BinOp::Add => Opcode::Add,
                BinOp::Sub => Opcode::Sub,
                BinOp::Mul => Opcode::Mul,
                BinOp::Div => Opcode::Div,
                BinOp::Rem => Opcode::Rem,
                BinOp::Eq => Opcode::Eq,
                BinOp::Ne => Opcode::Ne,
                BinOp::Lt => Opcode::Lt,
                BinOp::Le => Opcode::Le,
                BinOp::Gt => Opcode::Gt,
                BinOp::Ge => Opcode::Ge,
                BinOp::And | BinOp::Or => unreachable!(),
            });
            Ok(match op {
                BinOp::Add if ta.is_string() && tb.is_string() => Ty::String,
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
                    if ta == Ty::Number && tb == Ty::Number =>
                {
                    Ty::Number
                }
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => Ty::Unknown,
                _ => Ty::Bool,
            })
        }
    }
}

#[inline(never)]
fn compile_ternary(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    e: &Expr,
    c: &Expr,
    a: &Expr,
    b: &Expr,
    ValueScope(scope, locals, motion): ValueScope<'_>,
) -> Result<Ty, LowerError> {
    compile(l, asm, c, scope, locals)?;
    let key = e as *const Expr;
    let is_outer = !l.fn_budget.ternary_types.contains_key(&key);
    let want = if is_outer {
        let inferred = contract_types::infer_recording_ternaries(
            e,
            scope,
            &l.types.shapes,
            &mut l.fn_budget.ternary_types,
        )
        .ok();
        l.fn_budget.ternary_types.insert(key, inferred.clone());
        inferred
    } else {
        l.fn_budget.ternary_types.get(&key).cloned().flatten()
    };
    let otherwise = asm.label();
    let end = asm.label();
    asm.jump_if_false(otherwise);
    let ta_res = compile_value(l, asm, a, scope, locals, motion);
    let ta = match ta_res {
        Ok(ta) => ta,
        Err(err) => {
            if is_outer {
                l.fn_budget.ternary_types.clear();
            }
            return Err(err);
        }
    };
    if let Some(w) = &want {
        crate::tagged_enums::coerce_id(asm, &ta, w);
    }
    asm.jump(end);
    asm.place(otherwise);
    let tb_res = compile_value(l, asm, b, scope, locals, motion);
    let tb = match tb_res {
        Ok(tb) => tb,
        Err(err) => {
            if is_outer {
                l.fn_budget.ternary_types.clear();
            }
            return Err(err);
        }
    };
    if let Some(w) = &want {
        crate::tagged_enums::coerce_id(asm, &tb, w);
    }
    asm.place(end);
    if is_outer {
        l.fn_budget.ternary_types.clear();
    }
    Ok(want.unwrap_or_else(|| ta.unify(&tb).unwrap_or(Ty::Unknown)))
}

#[inline(never)]
fn compile_opt_match(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    subject: &Expr,
    var: &str,
    some: &Expr,
    none: &Expr,
    ValueScope(scope, locals, motion): ValueScope<'_>,
) -> Result<Ty, LowerError> {
    let bound_ty = match compile(l, asm, subject, scope, locals)? {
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
        var.to_owned(),
        Ref::Local(u32::from(index)),
        bound_ty,
    )]);
    let ta = compile_value(l, asm, some, &inner, locals, motion)?;
    *locals -= 1;
    asm.drop_local();
    asm.jump(end);
    asm.place(is_none);
    asm.simple(Opcode::Pop);
    let tb = compile_value(l, asm, none, scope, locals, motion)?;
    asm.place(end);
    Ok(ta.unify(&tb).unwrap_or(Ty::Unknown))
}

#[inline(never)]
fn compile_let(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    name: &str,
    value: &Expr,
    body: &Expr,
    ValueScope(scope, locals, motion): ValueScope<'_>,
) -> Result<Ty, LowerError> {
    // Evaluated once, then read from the locals stack, as an inline
    // `match` binds its value.
    let ty = compile(l, asm, value, scope, locals)?;
    asm.bind_local();
    let index = crate::next_local(locals, value.span())?;
    let mut inner = scope.clone();
    inner.push_let(name, u32::from(index), ty);
    let ty = compile_value(l, asm, body, &inner, locals, motion)?;
    *locals -= 1;
    asm.drop_local();
    Ok(ty)
}

/// `Shape(field=expr, …)` (LLP 1035.005.000 D3) and `base with { field: expr, … }`
/// (LLP 1249 D3), checked already: each field's value in declaration order, then
/// `Record`. An update binds its base once as a local and reads each kept field
/// from there, compiling `base` once without re-inferring.
fn record(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    shape: &str,
    args: &[Expr],
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ty, LowerError> {
    let base = match contract_types::records::base(args) {
        Some(b) => {
            compile(l, asm, b, scope, locals)?;
            asm.bind_local();
            Some((crate::next_local(locals, b.span())?, b.span()))
        }
        None => None,
    };
    emit_record_fields(l, asm, shape, args, base, scope, locals)
}

#[inline(never)]
fn compile_record_update(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    base_expr: &Expr,
    fields: &[Expr],
    span: Span,
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ty, LowerError> {
    let base_ty = compile(l, asm, base_expr, scope, locals)?;
    let Ty::Record(shape) = base_ty else {
        return err(
            "lower-record-base",
            format!("`with {{ … }}` updates a record value, given `{base_ty}`"),
            span,
        );
    };
    asm.bind_local();
    let local = crate::next_local(locals, base_expr.span())?;
    emit_record_fields(
        l,
        asm,
        &shape,
        fields,
        Some((local, base_expr.span())),
        scope,
        locals,
    )
}

#[cfg(test)]
std::thread_local! {
    /// Named-argument visits and field lookups performed by `emit_record_fields`.
    static RECORD_FIELD_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn emit_record_fields(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    shape: &str,
    args: &[Expr],
    base: Option<(u16, Span)>,
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ty, LowerError> {
    let fields: Vec<(String, Ty)> = l.types.shapes.map[shape].clone();
    // Resolve every supplied argument to its declared field slot once, then
    // emit values in declaration order (`LLP 1184`).
    let mut overrides: Vec<Option<&Expr>> = vec![None; fields.len()];
    for arg in args {
        let Expr::NamedArg(name, value, _) = arg else {
            continue;
        };
        #[cfg(test)]
        RECORD_FIELD_LOOKUPS.with(|count| count.set(count.get() + 1));
        if let Some((index, _)) = l.types.shapes.field(shape, name) {
            overrides[index].get_or_insert(value.as_ref());
        }
    }
    for (i, ((field, want_ty), named)) in fields.iter().zip(overrides).enumerate() {
        #[cfg(test)]
        RECORD_FIELD_LOOKUPS.with(|count| count.set(count.get() + 1));
        match (named, base) {
            (Some(value), _) => {
                let have = compile(l, asm, value, scope, locals)?;
                crate::tagged_enums::coerce_id(asm, &have, want_ty);
            }
            (None, Some((local, base_span))) => {
                asm.load_local(local);
                asm.field(field_operand(i, field, base_span)?);
            }
            (None, None) => {
                return err(
                    "lower-record-field",
                    format!("`{shape}(…)` has no `{field}`"),
                    args.first().map(Expr::span).unwrap_or_default(),
                )
            }
        }
    }
    let ty = Ty::Record(shape.to_owned());
    let id = l.ty_id(&ty)?;
    asm.record(id);
    if base.is_some() {
        *locals -= 1;
        asm.drop_local();
    }
    Ok(ty)
}

/// `sortBy(list, callback, direction?)` (@ref LLP 1116.016 §5): the list
/// bound as the next local, then the roster's `sortBy` on that list, its keys
/// (a `Map` of the callback over it) and whether it is descending:
///
/// ```text
/// <list> BindLocal; LoadLocal n; LoadLocal n; Map end <key> end:
/// Bool desc; Call sortBy; DropLocal
/// ```
///
/// So each key is computed once, on the `Map`'s list step, and the call
/// orders the items without running code.
fn sort_by(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    list: &Expr,
    callback: &Expr,
    rest: &[Expr],
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ty, LowerError> {
    let descending = match rest {
        [] => false,
        [Expr::Str(d, _)] if d == "asc" => false,
        [Expr::Str(d, _)] if d == "desc" => true,
        _ => {
            return err(
                "lower-sort-direction",
                "the direction of `sortBy` is `\"asc\"` or `\"desc\"`",
                callback.span(),
            )
        }
    };
    let listed = compile(l, asm, list, scope, locals)?;
    asm.bind_local();
    let at = crate::next_local(locals, list.span())?;
    asm.load_local(at);
    asm.load_local(at);
    let keys = callback_body(l, asm, Opcode::Map, listed.clone(), callback, scope, locals);
    *locals -= 1;
    keys?;
    asm.bool(descending);
    asm.call(Stdlib::SortBy);
    asm.drop_local();
    Ok(listed)
}

/// `map(list, callback)` or `filter(list, callback)` (LLP 1017.003 D5):
/// the list, then `Map`/`Filter` with the callback's body inline, the item
/// and its index the next two locals, which the VM binds for each run.
fn callback_call(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    f: Stdlib,
    list: &Expr,
    callback: &Expr,
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ty, LowerError> {
    let listed = compile(l, asm, list, scope, locals)?;
    let op = if f == Stdlib::Map {
        Opcode::Map
    } else {
        Opcode::Filter
    };
    let result = callback_body(l, asm, op, listed.clone(), callback, scope, locals)?;
    Ok(if f == Stdlib::Map {
        Ty::List(Box::new(result))
    } else {
        listed
    })
}

/// `op` (`Map` or `Filter`) over the list on the stack, of type `listed`,
/// with `callback`'s body inline: the type of what the body leaves.
fn callback_body(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    op: Opcode,
    listed: Ty,
    callback: &Expr,
    scope: &Scope,
    locals: &mut u16,
) -> Result<Ty, LowerError> {
    let Expr::Arrow { params, body, span } = callback else {
        return err(
            "lower-arrow-position",
            "a callback is an arrow function",
            callback.span(),
        );
    };
    let item = match &listed {
        Ty::List(item) | Ty::BoundedList(item, _) => (**item).clone(),
        _ => Ty::Unknown,
    };
    if params.len() > 2 {
        return err(
            "lower-arrow-parameters",
            "a callback takes the item and its index",
            *span,
        );
    }
    let end = asm.label();
    asm.each_item(op, end);
    let base = crate::next_local(locals, *span)?;
    crate::next_local(locals, *span)?;
    let mut inner = scope.clone();
    inner.push(
        params
            .iter()
            .zip([item, Ty::Number])
            .enumerate()
            .map(|(i, (p, t))| (p.clone(), Ref::Local(u32::from(base) + i as u32), t))
            .collect(),
    );
    let result = compile(l, asm, body, &inner, locals);
    *locals -= 2;
    let result = result?;
    asm.place(end);
    Ok(result)
}

fn concat_type(a: &Ty, b: &Ty, track_maxima: bool) -> Ty {
    if track_maxima {
        a.concatenated(b)
    } else {
        a.unify(b)
    }
    .unwrap_or(Ty::Unknown)
}

#[test]
fn concat_keeps_legacy_list_tracking_without_declared_maxima() {
    let list = Ty::List(Box::new(Ty::Number));
    for (left, right) in [(&Ty::Unknown, &list), (&list, &Ty::Unknown)] {
        assert_eq!(concat_type(left, right, false), list);
        assert_eq!(concat_type(left, right, true), Ty::Unknown);
    }
}

#[cfg(test)]
mod wide_record_tests {
    use super::RECORD_FIELD_LOOKUPS;
    use std::fmt::Write as _;

    fn wide_record_program(field_count: usize, partial_update: bool) -> String {
        let mut src = String::from("type Wide = {\n");
        for i in 0..field_count {
            writeln!(src, "  f{i}: number,").unwrap();
        }
        src.push_str("}\ncomponent App:\n  state w = Wide(");
        for (idx, i) in (0..field_count).rev().enumerate() {
            if idx > 0 {
                src.push_str(", ");
            }
            write!(src, "f{i}={i}").unwrap();
        }
        src.push_str(")\n  derive u = w with { ");
        if partial_update {
            write!(src, "f{}: 999, f0: 777", field_count - 1).unwrap();
        } else {
            for (idx, i) in (0..field_count).rev().enumerate() {
                if idx > 0 {
                    src.push_str(", ");
                }
                write!(src, "f{i}: {}", i + 1000).unwrap();
            }
        }
        src.push_str(" }\n  view:\n    text `${u.f0}`\n");
        src
    }

    fn seeded_quadratic_update_comparisons(field_count: usize) -> usize {
        // Scanning all N overrides from the start once per declared field for
        // one reverse-ordered constructor and one reverse-ordered full update.
        field_count * (field_count + 1)
    }

    #[test]
    fn wide_record_lowering_work_scales_linearly_and_emits_declaration_order() {
        for field_count in [64usize, 128, 256, 512] {
            let src = wide_record_program(field_count, false);
            let file = contract_syntax::parse(&src).unwrap();
            let checked = contract_types::check(&file, crate::tags::style).unwrap();
            let analysis = contract_analyze::check(&checked).unwrap();

            RECORD_FIELD_LOOKUPS.with(|count| count.set(0));
            let plan = crate::lower(&checked, &analysis, None)
                .unwrap_or_else(|e| panic!("field_count={field_count} lower failed: {e}"));
            let lookups = RECORD_FIELD_LOOKUPS.with(|count| count.get());

            // Constructor + full update: each visits N named args and N declared fields = 4N.
            let linear_bound = 4 * field_count;
            assert_eq!(
                lookups, linear_bound,
                "field_count={field_count}: expected exact linear work {linear_bound}, got {lookups}"
            );
            let seeded = seeded_quadratic_update_comparisons(field_count);
            assert!(
                seeded > linear_bound,
                "field_count={field_count}: seeded quadratic count {seeded} must exceed {linear_bound}"
            );

            // Verify bytecode emits numeric constants strictly in declaration order
            // (0..field_count for `w`, 1000..1000+field_count for `u`) despite reverse source order.
            let decoded = exact_plan::Plan::decode(&plan.encode()).unwrap();
            let extract_nums = |code: exact_plan::Code| -> Vec<f64> {
                let mut reader = exact_plan::bytes::Reader::new(decoded.code(code));
                let mut nums = Vec::new();
                while !reader.is_empty() {
                    let opcode = exact_plan::Opcode::from_wire(reader.u8().unwrap()).unwrap();
                    match opcode {
                        exact_plan::Opcode::Number => nums.push(reader.f64().unwrap()),
                        exact_plan::Opcode::LoadSlot
                        | exact_plan::Opcode::LoadDerive
                        | exact_plan::Opcode::Record => {
                            let _ = reader.u32().unwrap();
                        }
                        exact_plan::Opcode::LoadLocal | exact_plan::Opcode::Field => {
                            let _ = reader.u16().unwrap();
                        }
                        exact_plan::Opcode::BindLocal
                        | exact_plan::Opcode::DropLocal
                        | exact_plan::Opcode::Return => {}
                        other => panic!("unexpected opcode in wide record body: {other:?}"),
                    }
                }
                nums
            };
            let ctor_nums = extract_nums(decoded.slots[0].init);
            let expected_ctor: Vec<f64> = (0..field_count).map(|i| i as f64).collect();
            assert_eq!(ctor_nums, expected_ctor);

            let update_nums = extract_nums(decoded.derives[0].body);
            let expected_update: Vec<f64> = (0..field_count).map(|i| (i + 1000) as f64).collect();
            assert_eq!(update_nums, expected_update);
        }

        // Also verify partial `with` update preserves declaration order:
        // field 0 gets override 777, middle fields read Field(i) from local, last gets 999.
        let src = wide_record_program(64, true);
        let file = contract_syntax::parse(&src).unwrap();
        let checked = contract_types::check(&file, crate::tags::style).unwrap();
        let analysis = contract_analyze::check(&checked).unwrap();
        let plan = crate::lower(&checked, &analysis, None).unwrap();
        let decoded = exact_plan::Plan::decode(&plan.encode()).unwrap();
        let mut reader = exact_plan::bytes::Reader::new(decoded.code(decoded.derives[0].body));
        let mut fields_read = Vec::new();
        let mut nums = Vec::new();
        while !reader.is_empty() {
            let opcode = exact_plan::Opcode::from_wire(reader.u8().unwrap()).unwrap();
            match opcode {
                exact_plan::Opcode::Number => nums.push(reader.f64().unwrap()),
                exact_plan::Opcode::Field => fields_read.push(reader.u16().unwrap()),
                exact_plan::Opcode::LoadSlot
                | exact_plan::Opcode::LoadDerive
                | exact_plan::Opcode::Record => {
                    let _ = reader.u32().unwrap();
                }
                exact_plan::Opcode::LoadLocal => {
                    let _ = reader.u16().unwrap();
                }
                exact_plan::Opcode::BindLocal
                | exact_plan::Opcode::DropLocal
                | exact_plan::Opcode::Return => {}
                other => panic!("unexpected opcode in partial wide record update: {other:?}"),
            }
        }
        assert_eq!(nums, vec![777.0, 999.0]);
        assert_eq!(fields_read, (1u16..63).collect::<Vec<_>>());
    }
}

/// A record field's index as the `Field` operand, refused at `span` past the
/// last index one instruction addresses.
pub(crate) fn field_operand(index: usize, field: &str, span: Span) -> Result<u16, LowerError> {
    crate::operand(index, span, |most| {
        format!("field `{field}` is at index {index} of its record, past {most}, the last a field read addresses: move it and the fields after it into a nested shape")
    })
}

/// A list's or a site's member count as its operand, refused at `span`.
pub(crate) fn members(count: usize, span: Span) -> Result<u32, LowerError> {
    crate::operand(count, span, |most| {
        format!("this lists {count} members, past the {most} one instruction carries: build the list from data instead")
    })
}
