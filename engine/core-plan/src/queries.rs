use crate::code::Scan;
use alloc::{collections::BTreeSet, string::String, vec::Vec};
use exact_plan::{BindingKind, Code, EventKind, MutationMode, Opcode, Plan, StrId};
use exact_schema::{PropId, StyleId};

/// Inspect the command name and argument count, including compiled action bodies.
pub fn any_command(plan: &Plan, mut pred: impl FnMut(&str, u64) -> bool) -> bool {
    let (mut hit, mut scan) = (false, Scan::default());
    plan.each_code(&mut |code| {
        if hit {
            return;
        }
        let (bytes, _) = plan.read_code_at(code);
        scan.walk(&bytes, |ins| {
            if ins.op == Opcode::Command {
                let name = ins.string.map_or("", |id| plan.str(id));
                hit |= pred(name, ins.second);
            }
        });
    });
    hit
}

pub fn open_url_required(plan: &Plan) -> bool {
    any_command(plan, |name, n| name == "openURL" && n == 1)
}

/// Whether `plan` declares any native dialog / alertdialog / popover / commandfor bindings.
/// Shared between `engine/core-engine` (dialog row projection) and `engine/core-link`
/// (`--has-dialogs` product selection) (`P11`).
pub fn needs_dialogs(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .filter(|b| b.kind == BindingKind::Prop)
        .any(|b| {
            if b.id == PropId::Commandfor as u16
                || b.id == PropId::Popover as u16
                || b.id == PropId::Popovertarget as u16
                || b.id == PropId::ContextPopover as u16
            {
                return true;
            }
            let word = if b.id == PropId::AccessibilityRole as u16 {
                "alertdialog"
            } else if b.id == PropId::SemanticTag as u16 {
                "dialog"
            } else {
                return false;
            };
            let mut possible = false;
            let closed = crate::closed_words(plan, &b, |value| possible |= value == word);
            possible || !closed
        })
}

/// Name the command or status field that requires a linked update checker.
pub fn delivery_check_key(plan: &Plan) -> Option<&'static str> {
    if any_command(plan, |name, _| name == crate::DELIVERY_CHECK) {
        return Some(crate::DELIVERY_CHECK_KEY);
    }
    plan.resources.iter().find(|row| {
        plan.str(row.source) == "exactDelivery" && plan.field_index(row.ty, "checkStatus").is_some()
    })?;
    Some("resource.exactDelivery")
}

pub fn root_font_command_required(plan: &Plan) -> bool {
    any_command(plan, |name, _| name == crate::support::ROOT_FONT_COMMAND)
}

/// Select the native dialog action carrier from executable plan rows.
pub fn dialog_commands_required(plan: &Plan) -> bool {
    any_command(plan, |name, argc| {
        matches!(name, "showModal" | "showPopover" | "hidePopover")
            || (name == "close" && argc != 0)
    })
}

/// Select the native feedback carrier only for executable `haptic(kind)` calls.
pub fn haptic_commands_required(plan: &Plan) -> bool {
    any_command(plan, |name, _| name == "haptic")
}

/// Whether `plan` declares a virtualized list seek (`scrollIntoView` with 7 arguments).
pub fn list_seek_required(plan: &Plan) -> bool {
    any_command(plan, |name, argc| name == "scrollIntoView" && argc == 7)
}

/// Select the Back reader from the route plan's authored bindings.
pub fn back_guards_required(plan: &Plan) -> bool {
    plan.router.is_some()
        && plan.bindings.iter().any(|b| {
            b.kind == BindingKind::Prop
                && b.id == PropId::NavigationBack as u16
                && match *plan.read_code_at(b.expr).0 {
                    [op, a, b, c, d, ret]
                        if op == Opcode::Str as u8 && ret == Opcode::Return as u8 =>
                    {
                        !plan.str(StrId(u32::from_le_bytes([a, b, c, d]))).is_empty()
                    }
                    _ => true,
                }
        })
}

/// Names of the plan's app sources: rows no `fetches` or `modules` row answers
/// and the engine does not own.
pub fn app_source_names(plan: &Plan) -> impl Iterator<Item = &str> {
    plan.sources.iter().map(|s| plan.str(s.name)).filter(|n| {
        plan.fetch_named(n).is_none()
            && plan.module_named(n).is_none()
            && !exact_plan::host_owned_source(n)
    })
}

/// Owned list of [`app_source_names`].
pub fn app_sources(plan: &Plan) -> Vec<String> {
    app_source_names(plan).map(String::from).collect()
}

/// Whether `plan` declares any app source rows needing a call carrier.
pub fn has_app_sources(plan: &Plan) -> bool {
    app_source_names(plan).next().is_some()
}

fn uses_midi(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .any(|r| plan.str(r.source) == "exactMIDI")
        || plan.nodes.iter().any(|n| {
            n.handlers
                .iter()
                .any(|h| plan.handler(h).event == EventKind::Midimessage)
        })
        || any_command(plan, |name, _| {
            matches!(name, "sendMIDI" | "requestMIDIAccess")
        })
}

/// True only when no input, reply or frame can ever make this plan report a due
/// time: a host may link it with no clock receiver.
pub fn never_wakes(plan: &Plan) -> bool {
    let fetched = |name| plan.fetch_named(name).is_some();
    let activity = |name| matches!(name, "startActivity" | "updateActivity" | "endActivity");
    let quiet_read =
        |name| fetched(name) || (exact_plan::runner_owned_source(name) && !activity(name));
    let actions_quiet = plan.actions.iter().all(|row| {
        let mut ok = true;
        Scan::default().walk(&plan.code_at(row.body), |ins| {
            if ins.op == Opcode::Send {
                let name = ins.string.map_or("", |id| plan.str(id));
                ok &= fetched(name) || activity(name);
            }
        });
        ok
    });
    plan.timers.is_empty()
        && plan.mutation_failures.is_empty()
        && plan
            .mutations
            .iter()
            .all(|r| r.then.is_none() && r.mode != MutationMode::Queue)
        && plan.module_events.is_empty()
        && plan.tools.is_empty()
        && plan.modules.is_empty()
        && plan.views.is_empty()
        && plan.hatches.is_empty()
        && plan
            .sources
            .iter()
            .all(|r| fetched(plan.str(r.name)) || exact_plan::host_owned_source(plan.str(r.name)))
        && plan
            .resources
            .iter()
            .all(|r| !r.reader && quiet_read(plan.str(r.source)))
        && actions_quiet
        && plan.bindings.iter().all(|r| match r.kind {
            BindingKind::Prop => !matches!(
                PropId::from_wire(r.id),
                Some(PropId::ReorderFor | PropId::Datetime | PropId::Start | PropId::End)
            ),
            BindingKind::Style => !matches!(
                StyleId::from_bit(u32::from(r.id)),
                Some(StyleId::Transition | StyleId::Animation)
            ),
        })
        && plan.sequences.is_empty()
        && !uses_midi(plan)
}

/// App resources read by Canvas surface expressions that do not observe pending state.
pub fn surface_resource_reads(plan: &Plan, codes: impl Iterator<Item = Code>) -> BTreeSet<String> {
    let mut reads = BTreeSet::new();
    let mut observes_pending = BTreeSet::new();
    let mut derives = BTreeSet::new();
    let mut bodies: Vec<_> = codes.collect();
    let mut scan = Scan::default();
    while let Some(code) = bodies.pop() {
        let (bytes, _) = plan.read_code_at(code);
        scan.walk(&bytes, |ins| {
            let at = ins.operand as usize;
            match ins.op {
                Opcode::LoadDerive if derives.insert(at) => {
                    if let Some(row) = plan.derives.get(at) {
                        bodies.push(row.body);
                    }
                }
                Opcode::LoadResource => {
                    reads.insert(at);
                }
                Opcode::PendingResource | Opcode::CurrentResource => {
                    observes_pending.insert(at);
                }
                _ => {}
            }
        });
    }
    reads
        .difference(&observes_pending)
        .filter_map(|at| plan.resources.get(*at))
        .filter(|row| plan.resource_each(row).is_none())
        .map(|row| plan.str(row.name).into())
        .collect()
}
