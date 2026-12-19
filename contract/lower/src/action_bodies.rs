//! An expanded call contains its callee's statements (LLP 1089 D8). Only a
//! dispatch from a plan row needs a separate entry for a lifted action.

use crate::Sites;
use exact_plan::{ActionsId, Plan};
use std::collections::HashMap;

fn targets(plan: &mut Plan) -> impl Iterator<Item = &mut ActionsId> {
    plan.handlers
        .iter_mut()
        .map(|h| &mut h.action)
        .chain(plan.component_use_actions.iter_mut().map(|a| &mut a.target))
        .chain(plan.module_events.iter_mut().map(|e| &mut e.action))
        .chain(plan.timers.iter_mut().map(|t| &mut t.action))
        .chain(plan.tools.iter_mut().map(|t| &mut t.action))
        .chain(plan.sequences.iter_mut().filter_map(|s| s.ended.as_mut()))
        .chain(plan.mutation_failures.iter_mut().map(|m| &mut m.action))
        .chain(plan.mutations.iter_mut().filter_map(|m| m.then.as_mut()))
}

/// Keep all named root actions and all frame declarations. Only the lifted
/// rows between them are private to the expanded view.
pub(super) fn prune(plan: &mut Plan, sites: Option<&mut Sites>, instances: &[u32]) {
    if !instances.iter().any(|&owner| owner != 0) {
        return;
    }
    let mut keep: Vec<_> = instances.iter().map(|&owner| owner == 0).collect();
    keep.resize(plan.actions.len(), true);
    for id in targets(plan) {
        keep[id.0 as usize] = true;
    }
    if keep.iter().all(|&live| live) {
        return;
    }
    let mut live = 0;
    let ids: Vec<_> = keep
        .iter()
        .map(|&used| {
            let id = ActionsId(live);
            live += u32::from(used);
            used.then_some(id)
        })
        .collect();
    for id in targets(plan) {
        *id = ids[id.0 as usize].expect("dispatch target");
    }
    // Component definitions follow all lifted declarations, even for
    // a frame with an empty action-prop range.
    let removed = plan.actions.len() as u32 - live;
    for frame in &mut plan.component_def_frames {
        frame.action_props.start -= removed;
    }
    let mut retained = keep.iter();
    plan.actions.retain(|_| *retained.next().unwrap());
    if let Some(sites) = sites {
        let mut retained = keep.iter();
        sites.actions.retain(|_| *retained.next().unwrap());
        sites.writes.retain_mut(|(pc, _)| {
            let Some(id) = ids[(*pc >> 32) as usize] else {
                return false;
            };
            *pc = u64::from(id.0) << 32 | u64::from(*pc as u32);
            true
        });
        if let Some(commands) = &mut sites.commands {
            *commands = std::mem::take(commands)
                .into_iter()
                .filter_map(|((id, pc), span)| Some(((ids[id.0 as usize]?, pc), span)))
                .collect();
        }
    }
    compact(plan);
}

fn compact(plan: &mut Plan) {
    // Parameters and code can be shared with a retained row. Copy each
    // referenced range once, in order of first use.
    let params = std::mem::take(&mut plan.params);
    let writes = std::mem::take(&mut plan.writes);
    let mut starts = HashMap::new();
    for action in &mut plan.actions {
        let p = &mut action.params;
        p.start = *starts.entry(*p).or_insert_with(|| {
            let start = plan.params.len() as u32;
            plan.params
                .extend_from_slice(&params[p.start as usize..(p.start + p.len) as usize]);
            start
        });
        let w = &mut action.writes;
        let start = plan.writes.len() as u32;
        plan.writes
            .extend_from_slice(&writes[w.start as usize..(w.start + w.len) as usize]);
        w.start = start;
    }
    let code = std::mem::take(plan.code_mut());
    let mut bytes = Vec::new();
    let mut offsets = HashMap::new();
    plan.each_code_mut(&mut |c| {
        if c.len != 0 {
            c.offset = *offsets.entry(*c).or_insert_with(|| {
                let offset = bytes.len() as u32;
                bytes.extend_from_slice(&code[c.offset as usize..(c.offset + c.len) as usize]);
                offset
            });
        }
    });
    plan.replace_code(bytes);
}
