//! Admission for a literal document and its deferred route templates.
use super::{codes_for, projection, selection, Files};
use crate::{active, census::Census, expr, plan::Plan};
use exact_kernel_style::{NodeType, PropId, StyleId};
use exact_plan::bytecode::{instructions, Instruction};
use exact_plan::{
    ActivatePolicy, BindingKind, Code, EventKind, Opcode as Op, PaintPolicy, RegionKind,
    RenderPolicy, SlotsId, Stdlib, TypeKind,
};
use std::collections::BTreeSet;

fn code(plan: &Plan, body: Code) -> Vec<Instruction> {
    instructions(plan.code(body)).map(Result::unwrap).collect()
}

fn shape(ops: &[Instruction], expected: &[Op]) -> bool {
    ops.iter().map(|i| i.op).eq(expected.iter().copied())
}

fn call(i: &Instruction, name: Stdlib) -> bool {
    i.op == Op::Call && i.args[0] == name as u64
}

fn load_router(plan: &Plan, i: &Instruction) -> bool {
    i.op == Op::LoadSlot && plan.router == Some(SlotsId(i.args[0] as u32))
}

fn scalar_read(plan: &Plan, i: &Instruction) -> bool {
    i.op == Op::LoadSlot && !load_router(plan, i)
}

fn entry_field(plan: &Plan, ops: &[Instruction], index: u64) -> bool {
    let Some((field, entry)) = ops.split_last() else {
        return false;
    };
    field.op == Op::Field
        && field.args[0] == index
        && match entry {
            [router, top] => load_router(plan, router) && call(top, Stdlib::Top),
            [alias] => alias.op == Op::LoadDerive,
            _ => false,
        }
}

fn slot_kind(plan: &Plan, slot: SlotsId) -> TypeKind {
    plan.type_(plan.slot(slot).ty).kind
}

pub(crate) fn admitted(
    plan: &Plan,
    documents: &[(String, String)],
    census: &Census,
    tabs: &crate::tab_keys::Selection,
) -> bool {
    let Some(router) = plan.router else {
        return false;
    };
    let literal = |body| exact_plan::bytecode::is_literal(plan, plan.code(body));
    let path_segment = |segment: &str| {
        !segment.is_empty()
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    let route = |r: &exact_plan::RoutesRow| {
        let name = plan.str(r.name);
        let path = plan.str(r.pattern);
        r.render == RenderPolicy::Build
            && r.activate == ActivatePolicy::Inferred
            && r.paint == PaintPolicy::Settled
            && !r.tab
            && plan.str(r.pages).is_empty()
            && r.pages_args.len == 0
            && name.bytes().enumerate().all(|(index, byte)| {
                byte.is_ascii_alphabetic() || byte == b'_' || index > 0 && byte.is_ascii_digit()
            })
            && !name.is_empty()
            && (r.notfound && path.is_empty()
                || path == "/"
                || path.strip_prefix('/').is_some_and(|parts| {
                    parts.split('/').next() != Some("regions") && parts.split('/').all(path_segment)
                }))
    };
    let alias = |d: &exact_plan::DerivesRow| {
        d.owner.is_none()
            && !d.unsettled
            && matches!(code(plan, d.body).as_slice(),
            [input, top, end] if load_router(plan, input) && call(top, Stdlib::Top) && end.op == Op::Return)
    };
    let forward = |a: &exact_plan::ActionsRow, ops: &[Instruction]| {
        a.params.len == 1
            && a.writes.len == 1
            && plan
                .type_(plan.param(a.params.iter().next().unwrap()).ty)
                .kind
                == TypeKind::String
            && shape(
                ops,
                &[
                    Op::LoadSlot,
                    Op::LoadParam,
                    Op::Call,
                    Op::StoreSlot,
                    Op::Return,
                ],
            )
            && load_router(plan, &ops[0])
            && ops[1].args[0] == 0
            && call(&ops[2], Stdlib::Go)
            && ops[3].args[0] == u64::from(router.0)
    };
    let press = |a: &exact_plan::ActionsRow, ops: &[Instruction]| {
        a.params.is_empty()
            && a.writes.len == 1
            && !ops.iter().any(|i| load_router(plan, i))
            && (shape(
                ops,
                &[Op::LoadSlot, Op::Number, Op::Add, Op::StoreSlot, Op::Return],
            ) || matches!(ops, [value, store, end] if
                    matches!(value.op, Op::Str | Op::Bool | Op::Number)
                        && store.op == Op::StoreSlot && end.op == Op::Return)
                || shape(
                    ops,
                    &[
                        Op::LoadSlot,
                        Op::Call,
                        Op::Str,
                        Op::Eq,
                        Op::StoreSlot,
                        Op::Return,
                    ],
                ) && call(&ops[1], Stdlib::Trim)
                || shape(
                    ops,
                    &[
                        Op::LoadSlot,
                        Op::Call,
                        Op::Call,
                        Op::Number,
                        Op::Gt,
                        Op::JumpIfFalse,
                        Op::Str,
                        Op::Jump,
                        Op::Str,
                        Op::StoreSlot,
                        Op::Return,
                    ],
                ) && call(&ops[1], Stdlib::Trim)
                    && call(&ops[2], Stdlib::Length))
    };
    let input = |a: &exact_plan::ActionsRow, ops: &[Instruction]| {
        a.params.len == 1
            && a.writes.len == 1
            && shape(ops, &[Op::LoadParam, Op::StoreSlot, Op::Return])
            && ops[0].args[0] == 0
            && slot_kind(plan, SlotsId(ops[1].args[0] as u32)) == TypeKind::String
    };
    let validation = |a: &exact_plan::ActionsRow, ops: &[Instruction]| {
        a.params.is_empty()
            && (2..=7).contains(&a.writes.len)
            && a.writes
                .iter()
                .all(|id| slot_kind(plan, plan.write(id).slot) == TypeKind::String)
            && ops.iter().all(|i| match i.op {
                Op::LoadSlot => {
                    scalar_read(plan, i)
                        && slot_kind(plan, SlotsId(i.args[0] as u32)) == TypeKind::String
                }
                Op::Call => [
                    Stdlib::Trim,
                    Stdlib::IndexOf,
                    Stdlib::Split,
                    Stdlib::Length,
                    Stdlib::Includes,
                    Stdlib::Slice,
                    Stdlib::StartsWith,
                    Stdlib::EndsWith,
                ]
                .iter()
                .any(|name| call(i, *name)),
                Op::Str
                | Op::Number
                | Op::Eq
                | Op::Gt
                | Op::Add
                | Op::Not
                | Op::JumpIfFalse
                | Op::Jump
                | Op::BindLocal
                | Op::LoadLocal
                | Op::DropLocal
                | Op::StoreSlot
                | Op::Return => true,
                _ => false,
            })
    };
    let action = |a: &exact_plan::ActionsRow, event: Option<EventKind>| {
        let ops = code(plan, a.body);
        if event == Some(EventKind::Navigate) {
            return forward(a, &ops);
        }
        if a.writes.iter().any(|id| plan.write(id).slot == router) {
            return event.is_none() && forward(a, &ops);
        }
        match event {
            Some(EventKind::Input) => input(a, &ops),
            Some(EventKind::Press | EventKind::Submit) | None => {
                press(a, &ops) || validation(a, &ops) || event.is_none() && input(a, &ops)
            }
            _ => false,
        }
    };
    let scope = expr::Scope::default();
    let binding = |b: exact_plan::BindingsRow| {
        if literal(b.expr) {
            return b.kind != BindingKind::Prop
                || b.id != PropId::NavigationKey as u16
                    && (b.id != PropId::Text as u16
                        || expr::constant(plan, b.expr, &scope).is_some_and(|value| {
                            value.as_str().is_none_or(|s| !s.contains('\r'))
                        }));
        }
        let ops = code(plan, b.expr);
        if b.kind == BindingKind::Style {
            // The compiler derives a link tint from its baked address.
            return b.id == StyleId::TextColor as u16
                && shape(
                    &ops,
                    &[
                        Op::Str,
                        Op::Str,
                        Op::Eq,
                        Op::JumpIfFalse,
                        Op::Str,
                        Op::Jump,
                        Op::Str,
                        Op::Return,
                    ],
                )
                && ["inherit", "LinkText"].iter().all(|value| {
                    [4, 6]
                        .iter()
                        .any(|&i| plan.str(exact_plan::StrId(ops[i].args[0] as u32)) == *value)
                });
        }
        let prop = b.id;
        if prop == PropId::NavigationKey as u16 {
            return matches!(ops.split_last_chunk::<2>(), Some((entry, [convert, end]))
                if entry_field(plan, entry, 0) && call(convert, Stdlib::ToString) && end.op == Op::Return);
        }
        if prop == PropId::Text as u16 || prop == PropId::Value as u16 {
            return matches!(ops.as_slice(),
                [input, end] if end.op == Op::Return
                    && (scalar_read(plan, input) || prop == PropId::Text as u16 && input.op == Op::LoadItem))
                || prop == PropId::Text as u16
                    && matches!(ops.as_slice(),
                    [input, convert, end] if scalar_read(plan, input) && call(convert, Stdlib::ToString) && end.op == Op::Return);
        }
        prop == PropId::AccessibilityInvalid as u16
            && (matches!(ops.as_slice(), [input, end] if scalar_read(plan, input) && end.op == Op::Return)
                || matches!(ops.as_slice(), [input, convert, end]
                    if scalar_read(plan, input) && call(convert, Stdlib::ToString) && end.op == Op::Return)
                || shape(
                    &ops,
                    &[
                        Op::LoadSlot,
                        Op::Str,
                        Op::Eq,
                        Op::JumpIfFalse,
                        Op::Str,
                        Op::Jump,
                        Op::Str,
                        Op::Return,
                    ],
                ) && scalar_read(plan, &ops[0]))
    };
    let table = plan.route_table();
    let links = |(site, node): (usize, exact_plan::NodesRow)| {
        let has = |prop| {
            node.bindings.iter().any(|id| {
                let b = plan.binding(id);
                b.kind == BindingKind::Prop && b.id == prop as u16
            })
        };
        let link = has(PropId::Href);
        let markdown = has(PropId::Markup);
        if !link && !markdown {
            return true;
        }
        let repeated = crate::admission::repeated(plan, node.parent, node.arm);
        !(repeated && link)
            && (!markdown
                || crate::markup::content(plan, site).is_ok_and(|content| {
                    content.is_some_and(|content| {
                        content.links_allowed(|href| {
                            !repeated
                                && href.starts_with('/')
                                && !href.starts_with("//")
                                && table.matches_pattern(href).is_some()
                        })
                    })
                }))
    };
    let region = |r: &exact_plan::RegionsRow| {
        let ops = code(plan, r.subject);
        match r.kind {
            RegionKind::When => {
                literal(r.key)
                    && (matches!(ops.split_last_chunk::<3>(), Some((entry, [name, compare, end]))
                    if entry_field(plan, entry, 1) && name.op == Op::Str && compare.op == Op::Eq && end.op == Op::Return)
                        || shape(&ops, &[Op::LoadSlot, Op::Str, Op::Eq, Op::Return])
                            && scalar_read(plan, &ops[0]))
            }
            RegionKind::Each => {
                matches!(ops.split_last_chunk::<2>(), Some((items, [list, end]))
                if !items.is_empty() && items.iter().all(|i| i.op == Op::Str)
                    && list.op == Op::List && end.op == Op::Return)
                    && shape(&code(plan, r.key), &[Op::LoadItem, Op::Return])
            }
            _ => false,
        }
    };

    // The table is closed over executable forms. Literal presentation is baked
    // by the ordinary publisher. The route proof below only sees these forms.
    let rows = [
        ("publication", !census.development && !census.edit_only && census.paint.is_none()
            && census.pointer.css.is_empty() && plan.facts.viewport_bake.is_empty()
            && census.scheme_cookie.is_none() && tabs.script.is_none() && tabs.authored.is_empty()),
        ("routes", plan.routes.iter().filter(|r| !r.notfound).nth(1).is_some()
            && plan.routes.iter().all(route) && documents.len() == plan.routes.len()
            && plan.query_params.is_empty()
            && crate::route_scroll::scroll_kinds(plan).is_empty()),
        ("slots", plan.slots.iter().enumerate().all(|(index, s)| {
            router == SlotsId(index as u32) || s.owner.is_none() && !s.persist && !s.late
                && matches!(plan.type_(s.ty).kind, TypeKind::String | TypeKind::Bool | TypeKind::Number)
                && literal(s.init)
        })),
        ("derives", plan.derives.iter().all(alias)),
        ("actions", plan.actions.iter().all(|row| action(row, None))),
        ("handlers", plan.handlers.iter().all(|h| h.args.is_empty()
            && action(plan.action(h.action), Some(h.event)))),
        ("nodes", plan.nodes.iter().all(|n| n.surface.is_none()
            && matches!(n.node_type, t if [NodeType::View, NodeType::Text, NodeType::TextInput,
                NodeType::Pressable, NodeType::Control, NodeType::Head].iter().any(|kind| *kind as u8 == t)))),
        ("bindings", plan.bindings.iter().all(binding)),
        ("links", plan.nodes.iter().enumerate().all(links)),
        ("regions", plan.regions.iter().all(region)),
        ("effects", plan.resources.is_empty() && plan.mutations.is_empty() && plan.fetches.is_empty()
            && plan.module_events.is_empty() && plan.timers.is_empty() && plan.sequences.is_empty()
            && plan.surface_args.is_empty() && plan.activity_slots.is_empty() && plan.axes.is_empty()
            && plan.list_maxima.is_empty() && plan.locales.is_empty() && plan.format.is_none()
            && !crate::grouped::selected(plan) && !crate::window_mode::enabled(plan)
            && super::stack_views(plan).is_empty()),
    ];
    if !rows.iter().all(|(_, allowed)| *allowed) || !crate::routes::input(plan) {
        return false;
    }

    // Only proved route-name guards can remove arms. A local condition must
    // still account for callers and readers on both of its sides.
    let mut used = BTreeSet::new();
    let mut written = BTreeSet::new();
    let mut reached_derives = BTreeSet::new();
    for (url, _) in documents {
        let Ok(runner) = projection::boot(exact_plan::Plan::clone(plan), url) else {
            return false;
        };
        let mut selected = Plan::new(plan);
        selected.facts.route_arms = Some(selection(plan, &runner));
        let ops = active::walk(&selected, codes_for(&selected, false, &BTreeSet::new()));
        reached_derives.extend(
            ops.iter()
                .filter(|op| op.op == Op::LoadDerive)
                .map(|op| op.args[0]),
        );
        let local_writes: BTreeSet<_> = super::written_slots(&ops)
            .into_iter()
            .filter(|&id| router != SlotsId(id))
            .collect();
        let mut local_uses = local_writes.clone();
        local_uses.extend(
            ops.iter()
                .filter(|op| op.op == Op::LoadSlot)
                .map(|op| op.args[0] as u32),
        );
        if !local_writes.is_disjoint(&used) || !local_uses.is_disjoint(&written) {
            return false;
        }
        used.extend(local_uses);
        written.extend(local_writes);
    }
    // A root entry alias is total. Even if it is used only as a route guard,
    // the full session reaches it when it evaluates that guard.
    reached_derives.len() == plan.derives.len()
}

/// A literal document carries the full session's address rules at cold entry.
pub(super) fn opening(plan: &Plan) -> String {
    crate::routes::prelude(plan, true, false)
        + concat!(
            "let coldAddress;try{coldAddress=routeURL(location.pathname+location.search,true);",
            "if(coldAddress.url!==location.pathname+location.search)",
            "history.replaceState(history.state,'',coldAddress.url+location.hash);",
            "}catch(refusal){r.textContent=JSON.stringify(refusal);return;}"
        )
}

pub(super) const DOOR_GUARD: &str = "if(!window.navigation)return;";
// Admission restricts navigation to a single forward of the carried address.
pub(super) const PREPARE_CONTINUATION: &str =
    "const name=routeURL(destination).row.name,paint=regionPrepareView(name,regionViews.get(name),destination);";

pub(super) fn continuation_view(factory: &str) -> String {
    format!(
        "const regionViews=new Map();let regionCandidate=null;{factory}const view=()=>{{const name=routeTop()[1];if(regionCandidate?.[0]===name)return regionCandidate[1];const factory=regionViews.get(name);if(!factory)throw Error('Region not loaded: '+name);return factory();}}"
    )
}

pub(super) fn overlaps(generated: &Files, authored: &Files) -> bool {
    generated.keys().any(|path| {
        let directory = format!("{path}/");
        path.match_indices('/')
            .any(|(end, _)| authored.contains_key(&path[..end]))
            || authored.contains_key(path)
            || authored
                .range(directory.clone()..)
                .next()
                .is_some_and(|(file, _)| file.starts_with(&directory))
    })
}
