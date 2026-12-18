//! Opt-in framing admission census for compiled-once components (`LLP 1191` S4a,
//! `LLP 1243.002` D4, `P9`).
//!
//! Collects per-component admission stages, rejection reasons, observed context counts,
//! final emitted definitions, remaining inline uses, and final plan node count only when
//! explicitly requested via [`crate::LowerOptions::capture_framing_census`] or the
//! `EXACT_FRAMING_CENSUS` environment variable.

use crate::components::ContextKey;
use contract_syntax::{Expanded, File, Node, Span};
use exact_plan::Plan;
use std::collections::BTreeMap;

/// Final admission stage of one component declaration in a lowering pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramingStage {
    /// Compiled once as a pure-display `ComponentDef` (no `component_def_frames` row).
    Display,
    /// Compiled once as a Slice-B framed `ComponentDef`.
    Frame,
    /// Kept inline or fell back to inline expansion.
    Fallback,
}

impl FramingStage {
    /// Stable lowercase label used in diagnostic reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::Frame => "frame",
            Self::Fallback => "fallback",
        }
    }
}

/// Per-component framing admission record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentCensus {
    /// Component name as declared.
    pub name: String,
    /// Original declaration span.
    pub span: Span,
    /// Final admission stage.
    pub stage: FramingStage,
    /// First blocking rejection or fallback reason when [`FramingStage::Fallback`].
    pub rejection_reason: Option<String>,
    /// Observed use-site context counts (e.g. `"default"`, `"$a11y"`, `"tainted"`, `"unproved_tint"`).
    pub context_counts: BTreeMap<String, usize>,
    /// Final compiled `component_defs` names emitted for this component.
    pub final_defs: Vec<String>,
    /// Uses of this component that remained expanded inline.
    pub remaining_inline_uses: usize,
}

/// Whole-plan opt-in framing admission census.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FramingCensus {
    /// Per-component records (excluding the entry root component at index 0).
    pub components: Vec<ComponentCensus>,
    /// All final `component_defs` names emitted in the plan.
    pub final_defs: Vec<String>,
    /// Total compiled `component_uses` rows in the plan.
    pub total_compiled_uses: usize,
    /// Total component uses remaining expanded inline across the root and compiled bodies.
    pub remaining_inline_uses: usize,
    /// Final `plan.nodes.len()`.
    pub plan_nodes: usize,
    /// Whether `entry.rs` re-expanded frontend-unexpanded components after selective fallback.
    pub used_entry_fallback: bool,
}

impl FramingCensus {
    /// Seed a census with every non-root component declaration from `file`.
    pub(crate) fn new(file: &File) -> Self {
        let components = file
            .components
            .iter()
            .skip(1)
            .map(|c| ComponentCensus {
                name: c.name.clone(),
                span: c.span,
                stage: FramingStage::Fallback,
                rejection_reason: None,
                context_counts: BTreeMap::new(),
                final_defs: Vec::new(),
                remaining_inline_uses: 0,
            })
            .collect();
        Self {
            components,
            ..Self::default()
        }
    }

    fn entry_mut(&mut self, name: &str) -> Option<&mut ComponentCensus> {
        self.components.iter_mut().find(|c| c.name == name)
    }

    /// Mark every component that has no recorded reason yet with `reason`.
    pub(crate) fn reject_all_unset(&mut self, reason: &str) {
        for c in &mut self.components {
            if c.rejection_reason.is_none() {
                c.stage = FramingStage::Fallback;
                c.rejection_reason = Some(reason.to_owned());
            }
        }
    }

    /// Record a rejection reason for `name` (leaving an earlier specific reason intact).
    pub(crate) fn reject(&mut self, name: &str, reason: impl Into<String>) {
        if let Some(c) = self.entry_mut(name) {
            c.stage = FramingStage::Fallback;
            if c.rejection_reason.is_none() {
                c.rejection_reason = Some(reason.into());
            }
        }
    }

    /// Overwrite `name`'s stage to `Fallback` and record `reason` (for post-admission drops).
    pub(crate) fn drop_candidate(&mut self, name: &str, reason: impl Into<String>) {
        if let Some(c) = self.entry_mut(name) {
            c.stage = FramingStage::Fallback;
            c.rejection_reason = Some(reason.into());
        }
    }

    /// Record observed context counts for `name` from the latest site-classification pass.
    pub(crate) fn set_contexts(
        &mut self,
        name: &str,
        entries: &[(Span, Option<ContextKey>, Option<&'static str>)],
    ) {
        let Some(c) = self.entry_mut(name) else {
            return;
        };
        c.context_counts.clear();
        for &(_, ctx, bad_kind) in entries {
            let label = match (ctx, bad_kind) {
                (Some(ctx), _) => match ctx.suffix() {
                    "" => "default",
                    suffix => suffix,
                },
                (None, Some(kind)) => kind,
                (None, None) => "tainted",
            };
            *c.context_counts.entry(label.to_owned()).or_default() += 1;
        }
    }

    /// Record that `entry.rs` performed full re-expansion fallback.
    pub(crate) fn mark_entry_fallback(&mut self) {
        self.used_entry_fallback = true;
        for c in &mut self.components {
            c.stage = FramingStage::Fallback;
            if c.rejection_reason.is_none() {
                c.rejection_reason = Some("entry-fallback-reexpanded".into());
            }
        }
    }

    /// Populate final emitted defs, compiled uses, remaining inline uses, and `plan.nodes.len()`.
    pub(crate) fn finalize(
        &mut self,
        plan: &Plan,
        full_ex: &Expanded,
        selective: Option<&crate::components::Prepared>,
        used_entry_fallback: bool,
    ) {
        self.used_entry_fallback |= used_entry_fallback;
        self.plan_nodes = plan.nodes.len();
        self.total_compiled_uses = plan.component_uses.len();
        self.final_defs = plan
            .component_defs
            .iter()
            .map(|d| plan.str(d.name).to_owned())
            .collect();

        let framed_ids: std::collections::BTreeSet<u32> =
            plan.component_def_frames.iter().map(|f| f.def.0).collect();

        // Map each base component name to its emitted def names and whether any def is framed.
        let mut emitted_by_base: BTreeMap<String, (Vec<String>, bool)> = BTreeMap::new();
        for (idx, d) in plan.component_defs.iter().enumerate() {
            let def_name = plan.str(d.name).to_owned();
            let base = def_name.split('$').next().unwrap_or(&def_name).to_owned();
            let entry = emitted_by_base.entry(base).or_default();
            entry.0.push(def_name);
            entry.1 |= framed_ids.contains(&(idx as u32));
        }

        // Count remaining inline uses directly from instances minus retained `Node::Use` sites.
        let inline_counts = count_remaining_inline_uses(full_ex, selective);
        let mut total_inline = 0usize;
        for c in &mut self.components {
            if let Some((defs, is_framed)) = emitted_by_base.remove(&c.name) {
                c.final_defs = defs;
                c.stage = if is_framed {
                    FramingStage::Frame
                } else {
                    FramingStage::Display
                };
                c.rejection_reason = None;
            } else {
                c.final_defs.clear();
                c.stage = FramingStage::Fallback;
                if c.rejection_reason.is_none() {
                    c.rejection_reason = Some(if used_entry_fallback {
                        "entry-fallback-reexpanded".into()
                    } else {
                        "fallback".into()
                    });
                }
            }
            let rem = inline_counts.get(&c.name).copied().unwrap_or(0);
            c.remaining_inline_uses = rem;
            total_inline += rem;
        }
        self.remaining_inline_uses = total_inline;
    }

    /// Format a compact JSON line suitable for opt-in `EXACT_FRAMING_CENSUS` stderr output.
    pub fn to_json_string(&self) -> String {
        let components: Vec<serde_json::Value> = self
            .components
            .iter()
            .map(|c| {
                serde_json::json!({
                    "name": c.name,
                    "span": { "line": c.span.line, "col": c.span.col, "end_col": c.span.end_col, "source_id": c.span.source_id },
                    "stage": c.stage.as_str(),
                    "rejection_reason": c.rejection_reason,
                    "context_counts": c.context_counts,
                    "final_defs": c.final_defs,
                    "remaining_inline_uses": c.remaining_inline_uses,
                })
            })
            .collect();
        serde_json::json!({
            "components": components,
            "final_defs": self.final_defs,
            "total_compiled_uses": self.total_compiled_uses,
            "remaining_inline_uses": self.remaining_inline_uses,
            "plan_nodes": self.plan_nodes,
            "used_entry_fallback": self.used_entry_fallback,
        })
        .to_string()
    }
}

fn count_remaining_inline_uses(
    full_ex: &Expanded,
    selective: Option<&crate::components::Prepared>,
) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let Some(prep) = selective else {
        for inst in full_ex.instances.iter().skip(1) {
            *counts.entry(inst.component.clone()).or_default() += 1;
        }
        return counts;
    };
    for inst in prep.expanded.instances.iter().skip(1) {
        *counts.entry(inst.component.clone()).or_default() += 1;
    }
    for body_list in prep.expanded.body_instances.values() {
        for inst in body_list.iter().skip(1) {
            *counts.entry(inst.component.clone()).or_default() += 1;
        }
    }
    let mut retained: BTreeMap<&str, usize> = BTreeMap::new();
    for node in Node::walk(&prep.expanded.root.view) {
        if let Node::Use { name, .. } = node {
            *retained.entry(name.as_str()).or_default() += 1;
        }
    }
    let kept_names: std::collections::BTreeSet<&str> =
        prep.defs.keys().map(|(n, _)| n.as_str()).collect();
    for c in prep.called.iter().skip(1) {
        if kept_names.contains(c.name.as_str())
            && prep.expanded.body_instances.contains_key(&c.name)
        {
            for node in Node::walk(&c.view) {
                if let Node::Use { name, .. } = node {
                    *retained.entry(name.as_str()).or_default() += 1;
                }
            }
        }
    }
    for (name, ret) in retained {
        if let Some(total) = counts.get_mut(name) {
            *total = total.saturating_sub(ret);
        }
    }
    counts
}

/// Whether the compiler should print a census.
pub(crate) fn env_enabled() -> bool {
    std::env::var_os("EXACT_FRAMING_CENSUS").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Emit the opt-in framing census JSON line to stderr when `EXACT_FRAMING_CENSUS` is active.
pub(crate) fn emit_env_report(census: &FramingCensus) {
    eprintln!("EXACT_FRAMING_CENSUS {}", census.to_json_string());
}

/// Classify why a candidate failed per-site context grouping (called only when census is active).
pub(crate) fn site_drop_reason(
    all: &[(Span, Option<ContextKey>, Option<&'static str>)],
    had_valid_ctx: bool,
    had_groups: bool,
) -> &'static str {
    if all.is_empty() {
        return "no-reachable-uses";
    }
    if !had_valid_ctx {
        return if all
            .iter()
            .all(|&(_, _, kind)| kind == Some("unproved_tint"))
        {
            "unproved-svg-tint"
        } else {
            "tainted-or-missing-a11y-template"
        };
    }
    if !had_groups {
        "insufficient-context-uses"
    } else {
        "ambiguous-use-span"
    }
}

/// Record any components removed from `before` that are no longer in `after`.
pub(crate) fn record_pruned(
    census: Option<&mut FramingCensus>,
    before: &std::collections::BTreeSet<String>,
    after: &std::collections::BTreeSet<String>,
    reason: &'static str,
) {
    let Some(c) = census else {
        return;
    };
    for name in before.difference(after) {
        c.drop_candidate(name, reason);
    }
}
