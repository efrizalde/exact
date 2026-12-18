//! A package view's typed props and declared events (LLP 1133.021 §9 items
//! 1 and 2).
//!
//! - **A record or list prop** (`markers: MapMarker[]`) reaches the
//!   implementation as JSON text under the prop's name, in the one object of
//!   strings the view's props are. The pair's key is the list `[name,
//!   schema]`, and `NativeProps` writes the value by the schema
//!   (`stdlib::native_props`, `budget.js` `NP`): `0` a string, number or
//!   bool, `{"o": S}` an option, `{"l": S}` a list, `{"r": [[field, S], …]}`
//!   a record, whose fields the runtimes hold by position.
//! - **A declared event** (`{"event": "moveend", "args": ["MapCamera"]}`) is
//!   heard with `moveend=moved`. The implementation sends it as a message
//!   whose text is `{"exact:event": "moveend", "args": [...]}`; the handler
//!   is a `message` handler whose one bound argument is the marker
//!   `exact:event:moveend`, by which the runtimes choose it and decode the
//!   arguments by the action's parameter types.
//!
//! The driver reads each view's declaration from the app's packages and
//! passes it in [`crate::LowerOptions::declared_views`]; a prop it declares
//! is held to its type (`contract-view-prop`).

use crate::cx::LowerCx;
use crate::{err, LowerError, Lowerer};
use contract_syntax::{Attr, Expr};
use contract_types::native_view::{cases, check_handler, fits, Mismatch};
use contract_types::Ty;
use exact_plan::{ActionsId, Code, EventKind};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

/// What marks a declared event's handler: its bound argument's prefix.
pub const EVENT_MARKER: &str = "exact:event:";

/// One package view's declaration, as the bake reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeclaredView {
    /// The interface whose implementation serves the view.
    pub extension: String,
    /// Each declared prop's type as the interface writes it
    /// (`option<MapMarker[]>`).
    pub props: BTreeMap<String, String>,
    /// Props that each placement must supply.
    pub required: Vec<String>,
    /// Typed literal defaults for omitted props.
    pub defaults: serde_json::Map<String, Json>,
    /// Declared events and their argument types.
    pub events: contract_syntax::ViewEvents,
}

pub(crate) fn declared(cx: &LowerCx, tag: &str) -> Option<DeclaredView> {
    cx.declared_views.get(tag).cloned()
}

pub(crate) fn declarations(cx: &LowerCx) -> BTreeMap<String, DeclaredView> {
    cx.declared_views.clone()
}

pub(crate) fn used_extensions(
    cx: &LowerCx,
    nodes: &[contract_syntax::Node],
) -> std::collections::BTreeSet<String> {
    crate::native::module_tags_in(nodes)
        .iter()
        .filter_map(|(tag, _)| cx.declared_views.get(tag).map(|v| v.extension.clone()))
        .collect()
}

/// Whether the package view `tag` declares a prop named `name`.
pub(crate) fn declares_prop(cx: &LowerCx, tag: &str, name: &str) -> bool {
    cx.declared_views.get(tag).is_some_and(|v| {
        if v.extension.starts_with("local/") {
            v.props.contains_key(name) || v.events.contains_key(name)
        } else {
            v.props.contains_key(name) && crate::tags::renamed(name).is_none()
        }
    })
}

/// Whether string literal `value` is one of the cases enum declaration `decl` (or its option) names: a literal
/// infers to `string`, which no `enum<…>` admits otherwise.
pub(crate) fn names_case(decl: &str, value: &str) -> bool {
    let decl = decl.trim();
    let decl = (decl
        .strip_prefix("option<")
        .and_then(|d| d.strip_suffix('>')))
    .unwrap_or(decl);
    (decl.strip_prefix("enum<").and_then(|d| d.strip_suffix('>')))
        .is_some_and(|cases| cases.split('|').any(|c| c.trim() == value))
}

/// Inference can widen a choice of literals to string. Check its branches against the
/// package's vocabulary with the same contextual check used by component props.
pub(crate) fn accepts_prop(
    decl: &str,
    value: &Expr,
    ty: &Ty,
    scope: &contract_types::Scope,
    shapes: &contract_types::Shapes,
) -> bool {
    if fits(decl, ty) {
        return true;
    }
    if let Expr::Str(word, _) = value {
        return names_case(decl, word);
    }
    let span = value.span();
    let Some(want) = enum_prop(decl.trim(), ty, span) else {
        return false;
    };
    contract_types::ascribe(ty, value, &want, shapes, span, scope).is_ok()
}

fn enum_prop(
    decl: &str,
    ty: &Ty,
    span: contract_syntax::Span,
) -> Option<contract_syntax::TypeExpr> {
    use contract_syntax::TypeExpr;
    if let Some(inner) = decl
        .strip_prefix("option<")
        .and_then(|s| s.strip_suffix('>'))
    {
        return match ty {
            Ty::Option(t) => Some(TypeExpr::Option(
                Box::new(enum_prop(inner.trim(), t, span)?),
                span,
            )),
            _ => enum_prop(inner.trim(), ty, span),
        };
    }
    if let Some(inner) = decl
        .strip_suffix("[]")
        .or_else(|| decl.strip_prefix("list<")?.strip_suffix('>'))
    {
        let (Ty::List(t) | Ty::BoundedList(t, _)) = ty else {
            return None;
        };
        return Some(TypeExpr::List(
            Box::new(enum_prop(inner.trim(), t, span)?),
            span,
        ));
    }
    Some(TypeExpr::Enum(
        cases(decl)?.into_iter().map(str::to_owned).collect(),
        span,
    ))
}

impl Lowerer<'_> {
    /// `ty`'s schema (module doc); `None` for a type no JSON carries.
    pub(crate) fn prop_schema(&self, ty: &Ty, depth: u32) -> Option<Json> {
        if depth > 16 {
            return None;
        }
        Some(match ty {
            Ty::String | Ty::Enum(_) | Ty::Id(..) | Ty::Number | Ty::Bool => json!(0),
            Ty::Option(t) => json!({ "o": self.prop_schema(t, depth + 1)? }),
            Ty::List(t) | Ty::BoundedList(t, _) => json!({ "l": self.prop_schema(t, depth + 1)? }),
            Ty::Record(name) => {
                let fields = self.types.shapes.map.get(name)?;
                let mut out = Vec::new();
                for (field, t) in fields {
                    out.push(json!([field, self.prop_schema(t, depth + 1)?]));
                }
                json!({ "r": out })
            }
            _ => return None,
        })
    }

    /// `event=action` on a view that declares `event` with `args`: a
    /// `message` handler marked as the event's (module doc), the action's
    /// parameters a prefix of the event's arguments, each typed as one.
    pub(crate) fn view_event(
        &mut self,
        tag: &str,
        args: &[String],
        a: &Attr,
        handlers: &mut Vec<(EventKind, ActionsId, Vec<Code>)>,
    ) -> Result<(), LowerError> {
        let event = a.name.as_str();
        let Expr::Ident(name, _) = &a.value else {
            return err(
                "lower-handler",
                format!("`{event}=` on `{tag}` names an action of the root: `{event}=moved`"),
                a.span,
            );
        };
        let Some(ai) = self.action_names.get(name.as_str()).copied() else {
            return err(
                "lower-unknown-action",
                format!("`{name}` is not an action of the root"),
                a.span,
            );
        };
        let params = &self.types.components[0].actions[ai];
        match check_handler(params, args) {
            Ok(()) => {}
            Err(Mismatch::Arity) => {
                return err(
                    "lower-handler-arity",
                    format!(
                        "`{name}` takes {} parameters, and `{tag}`'s `{event}` carries {}: {}",
                        params.len(),
                        args.len(),
                        args.join(", ")
                    ),
                    a.span,
                )
            }
            Err(Mismatch::Argument(p, d)) => {
                return err(
                    "lower-handler-type",
                    format!("`{name}` takes `{p}` where `{tag}`'s `{event}` carries `{d}`"),
                    a.span,
                )
            }
        }
        let marker = (self.b).constant(&exact_plan::Value::str(&format!("{EVENT_MARKER}{event}")));
        handlers.push((EventKind::Message, self.actions[ai], vec![marker]));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{fits, names_case};
    use contract_types::native_view::receives;
    use contract_types::Ty;

    #[test]
    fn a_declared_type_admits_its_own_values() {
        let marker = Ty::Record("MapMarker".into());
        let markers = Ty::List(Box::new(marker.clone()));
        assert!(fits("option<MapMarker[]>", &markers));
        assert!(fits("MapMarker[]", &markers));
        assert!(fits("option<number>", &Ty::Option(Box::new(Ty::Number))));
        assert!(fits("handle<track>", &Ty::String));
        assert!(!fits("MapMarker[]", &marker));
        assert!(!fits("number", &Ty::String));
        assert!(!fits("Other[]", &markers));
    }

    #[test]
    fn a_string_literal_admits_an_enum_only_by_one_of_its_cases() {
        let kinds = "option<enum<plain|buy|order>>";
        assert!(!fits(kinds, &Ty::String));
        assert!(names_case(kinds, "order"));
        assert!(names_case("enum<plain|buy>", "plain"));
        assert!(!names_case(kinds, "rent"));
        assert!(!names_case("string", "order"));
    }

    /// A prop takes an enum whose every case it declares; an action
    /// parameter takes an event's enum when it holds every case the event
    /// carries. Both hold under `option` and `list`.
    #[test]
    fn an_enum_agrees_with_a_declaration_by_its_cases() {
        let cases = |cs: &[&str]| Ty::Enum(cs.iter().map(|c| c.to_string()).collect());
        let plain_buy = cases(&["plain", "buy"]);
        let rent = cases(&["rent"]);
        let rent_order = cases(&["rent", "order"]);
        let wrap = |t: &Ty| {
            [
                (t.clone(), "enum<rent|order>"),
                (Ty::Option(Box::new(t.clone())), "option<enum<rent|order>>"),
                (Ty::List(Box::new(t.clone())), "enum<rent|order>[]"),
            ]
        };
        for (t, decl) in wrap(&plain_buy) {
            assert!(!fits(decl, &t), "{t} given as {decl}");
            assert!(!receives(&t, decl), "{decl} received as {t}");
        }
        for (t, decl) in wrap(&rent) {
            assert!(fits(decl, &t), "{t} given as {decl}");
            assert!(!receives(&t, decl), "{decl} received as {t}");
        }
        for (t, decl) in wrap(&cases(&["rent", "order", "late"])) {
            assert!(!fits(decl, &t), "{t} given as {decl}");
            assert!(receives(&t, decl), "{decl} received as {t}");
        }
        assert!(fits("enum<order|rent>", &rent_order));
        assert!(receives(&rent_order, "enum<order|rent>"));
        // A string prop takes any enum; an enum parameter takes no string.
        assert!(fits("string", &plain_buy));
        assert!(!receives(&plain_buy, "string"));
    }
}
