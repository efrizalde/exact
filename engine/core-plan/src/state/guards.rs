//! Compiled route guard admission, settled-resource latching, and whole-tab validation
//! (`LLP 1212` D1/D2, `LLP 1212.001` D1/D2).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use alloc::collections::{BTreeMap, BTreeSet};
use exact_core::{CoreFault, Turn};
use exact_core_eval::routes::{self, Entry, Routes, ViewportGeometry};
use exact_core_eval::Step;
use exact_plan::{Plan, Value};

use super::{Image, State};

type Changes = BTreeMap<usize, Value>;

/// The router link supplies these operations at boot and during settlement.
pub struct RouteOps {
    #[cfg(not(exact_core_product))]
    pub(super) reload_value: fn(&Routes, &routes::Router) -> Value,
    pub(super) lower: fn(&Plan, &mut State, crate::BodyLink) -> Result<BTreeSet<usize>, String>,
    pub(super) guards: fn(&Plan, &State, &Changes, &BTreeSet<usize>, bool) -> Option<GuardWrites>,
    pub(super) reset: fn(&Routes, &Value, &Value) -> bool,
    pub(super) windows: fn(&Routes, &mut [(String, Vec<Value>)]) -> Result<(), super::ActionError>,
    pub(super) columns: fn(
        &Plan,
        &mut State,
        Option<&Value>,
        &mut Turn<'_>,
        ViewportGeometry,
    ) -> Result<(), CoreFault>,
    pub(super) stage_columns: fn(
        &Plan,
        &mut State,
        &Changes,
        bool,
        &mut Turn<'_>,
        &mut Option<super::splits::PaneStyleState>,
    ) -> Result<(), CoreFault>,
}

impl RouteOps {
    pub(crate) const fn selected<const DATA: bool>() -> &'static Self {
        const {
            &Self {
                #[cfg(not(exact_core_product))]
                reload_value: Routes::value,
                lower: lower_guards,
                guards: evaluate_active_and_tabs::<DATA>,
                reset: committed_reset,
                windows: prepare_windows,
                columns: super::splits::route_columns,
                stage_columns: super::splits::stage_columns,
            }
        }
    }
}

// A reset counts only if every committed visit is fresh across all tabs (LLP 1212.000 D4).
fn committed_reset(routes: &Routes, previous: &Value, next: &Value) -> bool {
    let (Some(old), Some(new)) = (routes.router(previous), routes.router(next)) else {
        return false;
    };
    new.next > old.next
        && new
            .tabs
            .iter()
            .flat_map(|t| &t.stack)
            .all(|e| e.id >= old.next)
}

fn prepare_windows(
    routes: &Routes,
    commands: &mut [(String, Vec<Value>)],
) -> Result<(), super::ActionError> {
    for (cmd, args) in commands {
        if cmd == "openWindow" {
            let raw = args
                .first()
                .and_then(Value::as_str)
                .ok_or(super::ActionError::RouterRefused)?;
            let canon = routes
                .canonical_url(raw)
                .map_err(|_| super::ActionError::RouterRefused)?;
            args[0] = Value::str(&canon);
        }
    }
    Ok(())
}

/// Compiled route guard rule lowered into a session (`LLP 1212.001` D1/D2).
pub(super) struct RouteGuardSpec {
    pub(super) route: usize,
    pub(super) steps: Vec<Step>,
    pub(super) redirect_to: usize,
    pub(super) resources: Vec<usize>,
}

/// 3-valued result of validating all retained tabs on a restored [`exact_route::Router`]
/// (`LLP 1212.001` D2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabGuardVerdict {
    Allow,
    Hold,
    Redirect,
}

/// Apply a redirect before the hold flag, both at boot and in a staged turn.
pub(super) struct GuardWrites {
    pub(super) slots: [Option<(usize, Value)>; 2],
    pub(super) reset: bool,
}

fn lower_guards(
    p: &Plan,
    state: &mut State,
    lower: crate::BodyLink,
) -> Result<BTreeSet<usize>, String> {
    let mut all = BTreeSet::new();
    for g in &p.route_guards {
        let steps = lower(&p.code_at(g.predicate))?;
        let resources: Vec<usize> = p
            .route_guard_resources(g)
            .into_iter()
            .map(|r| r as usize)
            .collect();
        all.extend(resources.iter().copied());
        state.route_guards.push(RouteGuardSpec {
            route: g.route.0 as usize,
            steps,
            redirect_to: g.redirect_to.0 as usize,
            resources,
        });
    }
    Ok(all)
}

/// Format a guard redirect URL, preserving `orig_url` + `orig_fragment` across multi-hop
/// chains, encoding `#fragment` inside `?next=`, and defensively suppressing `?next=`
/// when `cur_route == target.name` (`LLP 1212.001` D1).
fn guard_redirect_url(
    plan: &Plan,
    cur_route: &str,
    orig_url: &str,
    orig_fragment: &str,
    target_idx: usize,
) -> String {
    let target = &plan.routes[target_idx];
    let target_name = plan.str(target.name);
    let mut url = plan.str(target.pattern).to_owned();
    if cur_route == target_name {
        return url;
    }
    let accepts_next =
        plan.route_params.iter().any(|rp| {
            rp.route.0 as usize == target_idx && rp.is_query && plan.str(rp.name) == "next"
        }) || plan.query_params.iter().any(|q| plan.str(q.name) == "next");
    if accepts_next && !url.contains("next=") {
        let mut full_orig = orig_url.to_owned();
        if !orig_fragment.is_empty() && !full_orig.contains('#') {
            full_orig.push('#');
            full_orig.push_str(orig_fragment);
        }
        let sep = if url.contains('?') { '&' } else { '?' };
        url.push(sep);
        url.push_str("next=");
        url.push_str(&routes::encode_uri_component(&full_orig));
    }
    url
}

enum SingleVerdict {
    Allow,
    Hold,
    Redirect(usize),
}

/// Evaluate all guards on `route_idx` outermost-to-innermost, short-circuiting on first
/// `Hold` or `Redirect`. Fails closed on any non-`Bool(true)` or trap (`LLP 1212.001` D1/D2).
fn eval_route_rules<const DATA: bool>(
    plan: &Plan,
    state: &State,
    changes: &BTreeMap<usize, Value>,
    settled: &BTreeSet<usize>,
    route_idx: usize,
) -> SingleVerdict {
    let Some(run) = state.run else {
        return SingleVerdict::Allow;
    };
    let mut scope = Image::<DATA>::new(state, changes);
    for g in state.route_guards.iter().filter(|g| g.route == route_idx) {
        if !g.resources.iter().all(|r| settled.contains(r)) {
            return SingleVerdict::Hold;
        }
        let allowed = matches!(run(&g.steps, plan, &mut scope), Ok(Value::Bool(true)));
        if !allowed {
            return SingleVerdict::Redirect(g.redirect_to);
        }
    }
    SingleVerdict::Allow
}

fn route_index(routes: &routes::Routes, name: &str) -> Option<usize> {
    routes.table.routes.iter().position(|r| r.name == name)
}

/// Check every visit on every retained tab of `router` (bottom to top, outermost to
/// innermost guards; `LLP 1212.001` D1/D2).
pub(super) fn check_all_tabs<const DATA: bool>(
    plan: &Plan,
    state: &State,
    changes: &BTreeMap<usize, Value>,
    settled: &BTreeSet<usize>,
    router: &routes::Router,
) -> TabGuardVerdict {
    if state.route_guards.is_empty() {
        return TabGuardVerdict::Allow;
    }
    let Some(routes) = state.routes.as_ref() else {
        return TabGuardVerdict::Allow;
    };
    let mut verdict = TabGuardVerdict::Allow;
    for tab in &router.tabs {
        for entry in &tab.stack {
            let Some(ridx) = route_index(routes, &entry.name) else {
                continue;
            };
            match eval_route_rules::<DATA>(plan, state, changes, settled, ridx) {
                SingleVerdict::Allow => {}
                SingleVerdict::Hold => verdict = TabGuardVerdict::Hold,
                SingleVerdict::Redirect(_) => return TabGuardVerdict::Redirect,
            }
        }
    }
    verdict
}

fn tab_root_name(table: &routes::Table, mut idx: usize) -> Option<&str> {
    loop {
        let r = table.routes.get(idx)?;
        if r.tab {
            return Some(r.name.as_str());
        }
        idx = r.parent?;
    }
}

/// Evaluate route guards for active and background tabs in a bounded DAG fixpoint
/// (`<= routes.len()` hops), preserving original `?next=` across hops, handling depth-1
/// `Hold -> Redirect` safely, and failing closed on any redirect refusal (`LLP 1212.001` D1/D2).
fn evaluate_active_and_tabs<const DATA: bool>(
    plan: &Plan,
    state: &State,
    changes: &BTreeMap<usize, Value>,
    settled: &BTreeSet<usize>,
    boot: bool,
) -> Option<GuardWrites> {
    let routes = state.routes.as_ref()?;
    let current = |i: usize| {
        changes
            .get(&i)
            .or_else(|| state.graph.slots.get(i).map(|s| &s.value))
    };
    let slot = plan.router?.0 as usize;
    let hold = plan.route_hold_slot().map(|s| s.0 as usize);
    let was_holding = !boot && matches!(hold.and_then(current), Some(Value::Bool(true)));
    let writes = |redirect: Option<Value>, held: bool, reset| {
        let flag = hold.filter(|_| boot || held || was_holding);
        Some(GuardWrites {
            slots: [
                redirect.map(|v| (slot, v)),
                flag.map(|i| (i, Value::Bool(held))),
            ],
            reset,
        })
    };
    let Some(mut router) = routes.router(current(slot)?) else {
        return writes(None, false, false);
    };
    let Some(initial) = routes::top(&router) else {
        return writes(None, false, false);
    };
    let orig_url = initial.url.clone();
    let orig_fragment = initial.fragment.clone();
    let blocked = |stack: &[Entry]| {
        stack.iter().enumerate().find_map(|(pos, entry)| {
            let index = route_index(routes, &entry.name)?;
            let verdict = eval_route_rules::<DATA>(plan, state, changes, settled, index);
            (!matches!(verdict, SingleVerdict::Allow)).then_some((pos, verdict))
        })
    };
    let max_hops = plan.routes.len().max(1);
    let mut redirected_any = false;
    let mut is_reset = false;

    for _ in 0..max_hops {
        let Some(tab) = router.tabs.iter().find(|t| t.name == router.tab) else {
            break;
        };
        match blocked(&tab.stack) {
            None | Some((_, SingleVerdict::Allow)) => break,
            Some((_, SingleVerdict::Hold)) => return writes(None, true, false),
            Some((_, SingleVerdict::Redirect(target_idx))) => {
                let top = tab.stack.last()?;
                let target_url =
                    guard_redirect_url(plan, &top.name, &orig_url, &orig_fragment, target_idx);
                let stack_len = tab.stack.len();
                let target_tab = tab_root_name(&routes.table, target_idx);
                let same_tab = target_tab.is_none_or(|t| t == router.tab);
                let (next_router, refusal) =
                    if was_holding && !redirected_any && stack_len > 1 && same_tab {
                        let id_refs: Vec<&str> = routes
                            .identity_queries()
                            .iter()
                            .map(String::as_str)
                            .collect();
                        let (r, err) = routes::replace_entity(
                            &routes.table,
                            router.clone(),
                            &target_url,
                            &id_refs,
                        );
                        if err.is_none() {
                            (r, None)
                        } else {
                            routes::open(&routes.table, router, &target_url)
                        }
                    } else {
                        routes::open(&routes.table, router, &target_url)
                    };
                if refusal.is_some() {
                    return None;
                }
                router = next_router;
                redirected_any = true;
            }
        }
    }

    // Truncate a background stack before its first forbidden visit. A forbidden
    // root requires a reset. Hold lifted resources until the remaining tabs settle.
    let mut bg_reset_target: Option<usize> = None;
    let mut bg_hold = false;
    for tab in &mut router.tabs {
        if tab.name == router.tab {
            continue;
        }
        match blocked(&tab.stack) {
            None | Some((_, SingleVerdict::Allow)) => {}
            Some((_, SingleVerdict::Hold)) => bg_hold = true,
            Some((0, SingleVerdict::Redirect(target))) => {
                bg_reset_target = Some(target);
                break;
            }
            Some((pos, SingleVerdict::Redirect(_))) => {
                tab.stack.truncate(pos);
                redirected_any = true;
            }
        }
    }
    if let Some(target_idx) = bg_reset_target {
        let top_name = routes::top(&router).map(|e| e.name.as_str()).unwrap_or("");
        let target_url = guard_redirect_url(plan, top_name, &orig_url, &orig_fragment, target_idx);
        let (next_router, refusal) = routes::reset(&routes.table, router, &target_url);
        if refusal.is_some() {
            return None;
        }
        router = next_router;
        redirected_any = true;
        is_reset = true;
    } else if bg_hold && !redirected_any {
        return writes(None, true, false);
    }

    let redirect = redirected_any.then(|| routes.value(&router));
    if let Some(value) = &redirect {
        if !boot && !state.router?.admits(plan, routes, value) {
            return None;
        }
    }
    writes(redirect, false, is_reset)
}
