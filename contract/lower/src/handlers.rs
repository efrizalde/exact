//! A handler attribute: its action named, its arity and payload types
//! checked against the event (LLP 1006 §8, LLP 1017 P1b), its bound
//! arguments lowered.
use crate::{err, LowerError, Lowerer};
use contract_syntax::{Attr, Expr};
use contract_types::{Scope, Ty};
use exact_plan::{ActionsId, Code, EventKind};

/// `toggle` written on an element with no `popover`. HTML fires `toggle` at
/// a popover as it opens or closes, never at the button that opens it, and
/// every host dispatches it only to an element with `popover`, so here the
/// handler would never run. On a `button` it would also cost the button
/// its native face: a native button takes no `toggle` (LLP 1069.011 D5).
pub(crate) fn unheard_toggle(tag: &str, attrs: &[Attr], a: &Attr) -> Option<LowerError> {
    if a.name != "toggle" || attrs.iter().any(|a| a.name == "popover") {
        return None;
    }
    let instead = if tag == "dialog" {
        "a `dialog` says it closed with `close`"
    } else {
        "to act when it is pressed, use `press`"
    };
    Some(LowerError {
        id: "lower-handler-tag",
        message: format!("`toggle` fires at a popover as it opens or closes (HTML's `ToggleEvent`), never at the button that opens it, and this `{tag}` has no `popover`, so its `toggle` would never run. Write `toggle=` on the element with `popover` (its `newState` says which way it went); {instead}"),
        span: a.span,
    })
}

impl Lowerer<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handler(
        &mut self,
        tag: &str,
        event: &str,
        control: Option<&str>,
        a: &Attr,
        scope: &Scope,
        locals: u16,
        handlers: &mut Vec<(EventKind, ActionsId, Vec<Code>)>,
    ) -> Result<(), LowerError> {
        // HTML submits implicitly from a single-line input, never a
        // textarea, whose Enter breaks the line: one behaviour on
        // every host.
        if event == "submit" && tag == "textarea" {
            return err(
                "lower-handler-tag",
                "a `textarea` has no `submit`: its Enter breaks the line, as HTML's does; for Enter to send, take the key's event (`keydown=compose` with `action compose(k: string, e: KeyboardEvent)`) and, when `k == \"Enter\" and not e.shiftKey`, send and call `preventDefault()`",
                a.span,
            );
        }
        if (event == "beforeinput" || event == "selectionchange" && !crate::tags::paragraph(tag))
            && !contract_syntax::edits_text(control)
        {
            return err(
                "lower-attr-tag",
                format!("`{event}` requires a plain text input or textarea"),
                a.span,
            );
        }
        let (name, args, ai, action_param_tys) = self.handler_target(a)?;
        // The view is inlined, so a handler behind a child's `action`
        // prop names the real action here: its arity is checked now,
        // not at dispatch (LLP 1006 §8's circle-back; LLP 1017 P1b).
        let valid = contract_analyze::handler_accepts(
            contract_syntax::typed_event(event, control),
            args.len(),
            action_param_tys,
        );
        if !valid {
            let params: Vec<(String, Ty)> = if ai < self.root.actions.len() {
                (self.root.actions[ai].params.iter())
                    .map(|p| p.name.clone())
                    .zip(action_param_tys.iter().cloned())
                    .collect()
            } else {
                action_param_tys
                    .iter()
                    .enumerate()
                    .map(|(i, ty)| (format!("arg{i}"), ty.clone()))
                    .collect()
            };
            let arg_types: Vec<Option<Ty>> = args
                .iter()
                .map(|a| contract_types::infer(a, scope, &self.types.shapes).ok())
                .collect();
            return err(
                "lower-handler-arity",
                contract_analyze::handler_arity_message(
                    event, control, name, args, &params, &arg_types,
                ),
                a.span,
            );
        }
        // Then optionally its `ReorderEvent` (LLP 1094 D2), which the
        // arity rule holds to its type.
        if event == "reorderdrop"
            && action_param_tys[args.len()..]
                .get(..2)
                .is_none_or(|p| p != [Ty::String, Ty::Option(Box::new(Ty::String))])
        {
            return err(
                "lower-handler-type",
                "`reorderdrop` supplies string and option<string>, then optionally a `ReorderEvent`",
                a.span,
            );
        }
        if matches!(
            event,
            "pan"
                | "panrelease"
                | "detentrelease"
                | "heightrelease"
                | "transformgeometry"
                | "transformrelease"
        ) && action_param_tys[args.len()..]
            .iter()
            .any(|ty| *ty != Ty::Number)
        {
            return err(
                "lower-handler-type",
                format!("`{event}` supplies only numeric payload parameters"),
                a.span,
            );
        }
        let codes = self.handler_args(args, scope, locals)?;
        let kind = EventKind::from_name(event).expect("tag table admitted an unknown handler");
        handlers.push((kind, self.actions[ai], codes));
        Ok(())
    }

    pub(crate) fn handler_target<'a>(
        &self,
        a: &'a Attr,
    ) -> Result<(&'a str, &'a [Expr], usize, &[Ty]), LowerError> {
        let Some((name, args)) = crate::components_frames::split_action_arg(&a.value) else {
            return err(
                "lower-handler",
                "a handler is an action name or `action(args)`",
                a.span,
            );
        };
        let unknown = || LowerError {
            id: "lower-unknown-action",
            message: format!("`{name}` is not an action of the component"),
            span: a.span,
        };
        let &ai = self.action_names.get(name).ok_or_else(unknown)?;
        let component = &self.types.components[self.components.active_component];
        let params = if let Some(params) = component.actions.get(ai) {
            params
        } else {
            let &prop = self
                .components
                .active_action_prop_types
                .get(&ai)
                .ok_or_else(unknown)?;
            let Ty::Action(Some(params)) = &component.props[prop] else {
                return err(
                    "lower-unknown-action",
                    format!("`{name}` is not a typed action prop"),
                    a.span,
                );
            };
            params
        };
        Ok((name, args, ai, params))
    }

    pub(crate) fn handler_args(
        &mut self,
        args: &[Expr],
        scope: &Scope,
        locals: u16,
    ) -> Result<Vec<Code>, LowerError> {
        args.iter()
            .map(|arg| self.expr_code(arg, scope, locals))
            .collect()
    }
}
