//! Pre-flush adaptive split column and modal sheet container layout constraints, plus
//! native `empty=` placeholder activation (`LLP 1212.003` D1, `P1`).
//!
//! Runs inside the same `core.turn(...)` as boot, navigation settlement, viewport resize,
//! foldable hinge updates, or modal sheet container size updates—strictly *before*
//! `layout.flush()`—so split columns, modal sheet routes, and active `empty=` placeholders
//! lay out at exact container bounds with zero second layout turn. Returns immediately in
//! O(1) with no splits, presentation requests, modal bounds or mounted owners.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use alloc::collections::BTreeMap;
use exact_core::style_ir::{Display, StyleOperand, StylePropId, StyleValue};
use exact_core::{CoreFault, SlotId, Turn};
use exact_core_eval::routes::{
    active_split_layout, project_stacks_with_presentation_requests, ColumnRect, StackPresentation,
    ViewportGeometry,
};
use exact_plan::{Plan, Value};

pub use exact_core::layout_seam::OwnerBlock;

#[derive(Clone, Copy)]
struct PaneBounds {
    left: i32,
    width: i32,
    height: Option<i32>,
}

fn projected_bounds(column: &ColumnRect) -> Option<PaneBounds> {
    let units = |px: u32| i32::try_from(px.saturating_mul(64)).unwrap_or(i32::MAX);
    // AppKit mounts the entry directly in the outlet. Hosts with a native
    // column container place that container and lay out its child locally.
    (column.visible && column.width_px > 0).then(|| PaneBounds {
        left: if cfg!(exact_host_appkit) {
            units(column.x_px)
        } else {
            0
        },
        width: units(column.width_px),
        height: None,
    })
}

#[derive(Clone, Default)]
pub(super) struct SavedPane {
    props: [Option<StyleOperand>; 8],
    bounds: Option<PaneBounds>,
    compact_width: Option<i32>,
    owner: Option<OwnerBlock>,
    chain: Option<alloc::rc::Rc<[super::NativeBand]>>,
    clearance: [i32; 4],
    intrinsic_height: bool,
    policy: OwnerPolicy,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct OwnerPolicy {
    resize_content: bool,
    // Only a visible bar with a bound scroll view can release the top.
    scroll_bar: Option<bool>,
    ignored: u8,
}

impl OwnerPolicy {
    fn reserved(self, cover: bool) -> u8 {
        let container = if cover { 0 } else { 15 };
        let top = u8::from(self.scroll_bar == Some(true));
        let keyboard = if self.resize_content { 16 } else { 0 };
        ((container & !top) | keyboard) & !self.ignored
    }
}

impl SavedPane {
    fn set_owner(&mut self, mut owner: Option<OwnerBlock>, policy: OwnerPolicy) -> bool {
        self.policy = policy;
        if let Some(block) = &mut owner {
            block.reserved = policy.reserved(block.cover);
        }
        if self.owner == owner {
            return false;
        }
        self.owner = owner;
        if owner.is_none() {
            self.chain = None;
        }
        if let Some(block) = owner {
            self.clearance = block.band;
            retain_edges(&mut self.clearance, block.reserved);
            if block.reserved & 16 != 0 {
                // Physical regions overlap. Preserve the full measurement for
                // readers even if the keyboard covers the entire content box.
                let keys = block
                    .keyboard
                    .unwrap_or_default()
                    .min(block.size.height - self.clearance[0]);
                self.clearance[2] = self.clearance[2].max(keys);
            }
        }
        true
    }

    fn changed_policy(&self, turn: &Turn<'_>, slot: SlotId) -> Option<OwnerPolicy> {
        self.owner?;
        let mut next = self.policy;
        if next.scroll_bar.is_some() {
            next.scroll_bar = turn.staged_transparent_bar(slot).or(next.scroll_bar);
        }
        if let Some(StyleOperand::Value(StyleValue::Keyword(bits))) =
            turn.inline_style_value(slot, StylePropId::SAFE_AREA)
        {
            next.ignored = bits as u8;
        }
        (next != self.policy).then_some(next)
    }

    /// A mounted controller supersedes the route projection until it withdraws its report.
    fn allocation(&self) -> Option<(i32, i32, i32, Option<i32>)> {
        if let Some(owner) = self.owner {
            let [top, right, bottom, left] = self.clearance;
            Some((
                left,
                top,
                owner.size.width - left - right,
                (!self.intrinsic_height).then_some(owner.size.height - top - bottom),
            ))
        } else {
            self.bounds.map(|b| (b.left, 0, b.width, b.height))
        }
    }

    fn container(&self) -> Option<(i32, Option<i32>)> {
        self.allocation()
            .map(|(_, _, w, h)| (w, h))
            .or_else(|| self.compact_width.map(|w| (w, None)))
    }

    fn overrides(&self) -> [Option<StyleValue>; 8] {
        use StyleValue::{Auto, Keyword, Length};
        let Some((x, y, width, height)) = self.allocation() else {
            return [None; 8];
        };
        [
            Some(Keyword(2)),
            Some(Length(y)),
            Some(Length(x)),
            Some(Auto),
            // The explicit height and top already constrain a mounted sheet. Leave
            // its authored bottom live so a reactive change to auto is observable.
            height
                .filter(|_| !self.owner.is_some_and(|b| b.minimum_margins.is_some()))
                .map(|_| Auto),
            Some(Keyword(1)),
            Some(Length(width)),
            height.map(Length),
        ]
    }

    fn apply(
        &mut self,
        turn: &mut Turn<'_>,
        slot: SlotId,
        previous: [Option<StyleValue>; 8],
    ) -> Result<(), CoreFault> {
        let next = self.overrides();
        for (i, prop) in PANE_PROPS.into_iter().enumerate() {
            if previous[i].is_none() && next[i].is_none() {
                continue;
            }
            // Retain reactive writes made while the host controlled this property.
            let live = turn.inline_style_value(slot, prop);
            if previous[i].is_none() || live != previous[i].map(StyleOperand::Value) {
                self.props[i] = live;
            }
            let value = next[i].map(StyleOperand::Value).or(self.props[i]);
            if live != value {
                turn.set_style_value(slot, prop, value)?;
            }
        }
        Ok(())
    }

    fn overwritten(&self, turn: &Turn<'_>, slot: SlotId) -> bool {
        PANE_PROPS
            .into_iter()
            .zip(self.overrides())
            .any(|(prop, value)| {
                value.is_some()
                    && turn.inline_style_value(slot, prop) != value.map(StyleOperand::Value)
            })
    }
}

#[derive(Clone, Default)]
pub(super) struct PaneStyleState {
    pub(super) saved: BTreeMap<SlotId, SavedPane>,
    pub(super) requests: Option<BTreeMap<u64, StackPresentation>>,
    pub(super) modal_bounds: BTreeMap<u32, (i32, i32)>,
}

impl PaneStyleState {
    pub(super) fn any_saved_pane_overwritten(&self, turn: &Turn<'_>) -> bool {
        self.saved.iter().any(|(&slot, entry)| {
            turn.layout_parent(slot).is_none()
                || entry.overwritten(turn, slot)
                || entry.changed_policy(turn, slot).is_some()
        })
    }
}

impl<const DATA: bool, const SELECT: u32> super::Session<DATA, SELECT> {
    pub fn presentation_request(&self, visit: u64) -> Option<StackPresentation> {
        self.state
            .as_ref()?
            .split_saved_styles
            .requests
            .as_ref()?
            .get(&visit)
            .copied()
    }

    fn ignored_edges(&self, slot: SlotId) -> u8 {
        match self
            .core
            .computed_style(slot)
            .and_then(|style| style.extension(StylePropId::SAFE_AREA))
        {
            Some(StyleValue::Keyword(bits)) => bits as u8,
            _ => 0,
        }
    }

    /// A detached result controller may withdraw only an allocation it held.
    pub fn has_content_owner(&self, slot: SlotId) -> bool {
        self.state
            .as_ref()
            .and_then(|s| s.split_saved_styles.saved.get(&slot))
            .is_some_and(|pane| pane.owner.is_some())
    }

    /// A named scroll can mount or retire without a new controller measurement.
    /// Stage the controller changes with native headers so a refusal leaves both intact.
    pub fn set_navigation_coverage(
        &mut self,
        leaving: &[SlotId],
        entering: &[SlotId],
        bars: impl Iterator<Item = (SlotId, Option<bool>)>,
    ) -> Result<bool, exact_core::CoreVerdict> {
        let mut updates = Vec::new();
        let mut changed = !leaving.is_empty() || !entering.is_empty();
        if let Some(state) = self.state.as_ref() {
            for (slot, bar) in bars {
                let Some(pane) = state.split_saved_styles.saved.get(&slot) else {
                    continue;
                };
                if pane.policy.scroll_bar == bar
                    || !pane.owner.is_some_and(|o| o.minimum_margins.is_some())
                {
                    continue;
                }
                let mut next = pane.clone();
                let policy = OwnerPolicy {
                    scroll_bar: bar,
                    ..pane.policy
                };
                let resize = next.set_owner(pane.owner, policy);
                changed |= resize;
                updates.push((slot, next, resize, pane.overrides()));
            }
        }
        if changed {
            self.core.turn(|turn| {
                for &id in leaving {
                    turn.set_covered(id, false)?;
                }
                for &id in entering {
                    turn.set_covered(id, true)?;
                }
                for (slot, pane, resize, previous) in &mut updates {
                    if *resize {
                        pane.apply(turn, *slot, *previous)?;
                        turn.set_owner(*slot, pane.owner, pane.container())?;
                    }
                }
                Ok(())
            })?;
        }
        if let Some(state) = self.state.as_mut() {
            for (slot, pane, _, _) in updates {
                state.split_saved_styles.saved.insert(slot, pane);
            }
        }
        Ok(changed)
    }

    /// Stage one mounted route's allocation in the same transaction as layout.
    pub fn update_owner(
        &mut self,
        slot: SlotId,
        owner: Option<OwnerBlock>,
        modal_route: Option<u32>,
        resize_content: bool,
        scroll_bar: Option<bool>,
    ) -> Result<bool, exact_core::CoreVerdict> {
        let Some(state) = self.state.as_ref() else {
            return Ok(false);
        };
        let mut pane = state
            .split_saved_styles
            .saved
            .get(&slot)
            .cloned()
            .unwrap_or_default();
        // A fit detent measures the content. Feeding its current sheet height back
        // as a constraint would lock that measurement to the last selected stop.
        let intrinsic_height = owner.is_some()
            && modal_route.is_some_and(|route| route_uses_fit_content_detent(&self.plan, route))
            && !(owner.is_some_and(|block| block.minimum_margins.is_some())
                && self.core.computed_style(slot).is_some_and(|style| {
                    // After the first report the controller supplies the pinned height.
                    let pinned = pane.owner.is_some() && !pane.intrinsic_height;
                    style.insets[2] == StyleValue::Length(0)
                        && (pinned || style.height == StyleValue::Auto)
                }));
        let policy = OwnerPolicy {
            resize_content,
            scroll_bar,
            ignored: self.ignored_edges(slot),
        };
        let previous = pane.overrides();
        let policy_changed = pane.policy != policy;
        let changed = pane.set_owner(owner, policy) || pane.intrinsic_height != intrinsic_height;
        if changed {
            pane.intrinsic_height = intrinsic_height;
            self.core.turn(|turn| {
                pane.apply(turn, slot, previous)?;
                turn.set_owner(slot, pane.owner, pane.container())
            })?;
        } else if !policy_changed {
            return Ok(false);
        }
        let saved = &mut self.state.as_mut().unwrap().split_saved_styles.saved;
        if pane.container().is_none() {
            saved.remove(&slot);
        } else {
            saved.insert(slot, pane);
        }
        Ok(changed)
    }

    pub fn set_native_chain(&mut self, slot: SlotId, entries: &[super::NativeBand]) -> bool {
        let Some(pane) = self
            .state
            .as_mut()
            .and_then(|state| state.split_saved_styles.saved.get_mut(&slot))
        else {
            return false;
        };
        if pane.owner.is_none() || pane.chain.as_deref().unwrap_or_default() == entries {
            return false;
        }
        pane.chain = (!entries.is_empty()).then(|| entries.into());
        true
    }

    pub(super) fn native_chain(
        &self,
        slot: SlotId,
        document: Option<&alloc::rc::Rc<[super::NativeBand]>>,
    ) -> Option<alloc::rc::Rc<[super::NativeBand]>> {
        let saved = &self.state.as_ref()?.split_saved_styles.saved;
        let mut id = slot;
        loop {
            if let Some(pane) = saved.get(&id).filter(|p| p.owner.is_some()) {
                return pane.chain.clone();
            }
            let Some(parent) = self.core.layout_output(id)?.parent else {
                return document.cloned();
            };
            id = parent;
        }
    }

    /// Depth of the nearest reported band's overlap with a box, in layout units.
    pub fn local_safe_area(&self, slot: SlotId) -> Option<[i32; 4]> {
        self.observe_port(slot, None)
            .map(|(overlap, _, _, _)| overlap)
    }

    /// Scroll clearance honors the port's own ignored edges. Keep physical
    /// safe-area measurements intact for env() and local_safe_area().
    pub fn port_observation(
        &self,
        slot: SlotId,
        document: Option<OwnerBlock>,
    ) -> Option<([i32; 4], [i32; 4], i64, Option<i32>)> {
        let mut terms = self.observe_port(slot, document)?;
        retain_edges(&mut terms.0, !self.ignored_edges(slot));
        Some(terms)
    }

    fn observe_port(
        &self,
        slot: SlotId,
        document: Option<OwnerBlock>,
    ) -> Option<([i32; 4], [i32; 4], i64, Option<i32>)> {
        let OwnerFrame {
            owner,
            rect: [x, y, width, height],
            consumed,
        } = self.owner_frame(slot, document)?;
        let owner = owner?;
        if consumed {
            return Some(([0; 4], [0; 4], i64::MAX, None));
        }
        let overlap = owner.overlap(x, y, width, height);
        let gaps = [
            y,
            i64::from(owner.size.width) - x - width,
            i64::from(owner.size.height) - y - height,
            x,
        ];
        let mut reach = [0; 4];
        for (i, gap) in gaps.into_iter().enumerate() {
            if !owner.cover && gap == i64::from(owner.band[i]) {
                reach[i] = owner.band[i];
            }
        }
        Some((
            overlap,
            reach,
            (gaps[2] - i64::from(reach[2])).max(0),
            owner.keyboard,
        ))
    }

    pub(super) fn owner_frame(
        &self,
        slot: SlotId,
        document: Option<OwnerBlock>,
    ) -> Option<OwnerFrame> {
        let saved = &self.state.as_ref()?.split_saved_styles.saved;
        let mut id = slot;
        let mut layout = self.core.layout_output(id)?;
        let (width, height) = (i64::from(layout.rect.width), i64::from(layout.rect.height));
        let (mut x, mut y) = (0i64, 0i64);
        let mut consumed = false;
        loop {
            x += i64::from(layout.rect.x);
            y += i64::from(layout.rect.y);
            let reported = saved.get(&id).and_then(|pane| pane.owner);
            if reported.is_some() || layout.parent.is_none() {
                return Some(OwnerFrame {
                    owner: reported.or(document),
                    rect: [x, y, width, height],
                    consumed,
                });
            }
            id = layout.parent?;
            layout = self.core.layout_output(id)?;
            consumed |= self
                .core
                .layout_extended(id)
                .is_some_and(|e| e.scroll().is_some());
        }
    }
}

pub(super) struct OwnerFrame {
    pub(super) owner: Option<OwnerBlock>,
    pub(super) rect: [i64; 4],
    pub(super) consumed: bool,
}

fn retain_edges(depths: &mut [i32; 4], mask: u8) {
    for (edge, depth) in depths.iter_mut().enumerate() {
        if mask & (1 << edge) == 0 {
            *depth = 0;
        }
    }
}

fn enclosing_outlet(turn: &Turn<'_>, mut id: SlotId, outlets: &[SlotId]) -> Option<SlotId> {
    while let Some(parent) = turn.layout_parent(id) {
        if outlets.contains(&parent) {
            return Some(parent);
        }
        id = parent;
    }
    None
}

const PANE_PROPS: [StylePropId; 8] = [
    StylePropId::POSITION,
    StylePropId::TOP,
    StylePropId::LEFT,
    StylePropId::RIGHT,
    StylePropId::BOTTOM,
    StylePropId::BOX_SIZING,
    StylePropId::WIDTH,
    StylePropId::HEIGHT,
];

fn route_uses_fit_content_detent(plan: &Plan, route_one_based: u32) -> bool {
    let Some(idx) = route_one_based.checked_sub(1) else {
        return false;
    };
    let Some(route) = plan.routes.get(idx as usize) else {
        return false;
    };
    plan.str(route.detents)
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .any(|w| w == "fit-content")
}

fn set_pane_bounds(
    turn: &mut Turn<'_>,
    saved: &mut BTreeMap<SlotId, SavedPane>,
    slot: SlotId,
    bounds: Option<PaneBounds>,
    compact_width: Option<i32>,
) -> Result<(), CoreFault> {
    if bounds.is_none() && compact_width.is_none() && !saved.contains_key(&slot) {
        return Ok(());
    }
    let pane = saved.entry(slot).or_default();
    let previous = pane.overrides();
    let previous_size = pane.container();
    pane.bounds = bounds;
    pane.compact_width = compact_width;
    if pane.container() != previous_size {
        turn.set_owner(slot, None, pane.container())?;
    }
    pane.apply(turn, slot, previous)?;
    if pane.container().is_none() {
        saved.remove(&slot);
    }
    Ok(())
}

fn set_placeholder_bounds(
    turn: &mut Turn<'_>,
    saved: &mut BTreeMap<SlotId, SavedPane>,
    slot: SlotId,
    bounds: Option<PaneBounds>,
) -> Result<(), CoreFault> {
    let display = if bounds.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    turn.set_style_value(
        slot,
        StylePropId::DISPLAY,
        Some(StyleOperand::Value(StyleValue::Display(display))),
    )?;
    set_pane_bounds(turn, saved, slot, bounds, None)
}

pub(super) fn stage_columns(
    plan: &Plan,
    state: &mut super::State,
    changes: &BTreeMap<usize, Value>,
    has_demands: bool,
    turn: &mut Turn<'_>,
    before: &mut Option<PaneStyleState>,
) -> Result<(), CoreFault> {
    let staged_router = plan.router.and_then(|slot| changes.get(&(slot.0 as usize)));
    let needs_pane_styles = !plan.route_splits.is_empty()
        || (state.split_saved_styles.requests.is_some()
            && turn.pane_requests_changed(crate::vocab::PropId::NavigationPresentation as u16))
        || ((staged_router.is_some()
            || has_demands
            || state.split_saved_styles.any_saved_pane_overwritten(turn))
            && (!state.split_saved_styles.modal_bounds.is_empty()
                || !state.split_saved_styles.saved.is_empty()));
    if needs_pane_styles {
        if let Some(geom) = state.split_geometry {
            *before = Some(state.split_saved_styles.clone());
            route_columns(plan, state, staged_router, turn, geom)?;
        }
    }
    Ok(())
}

/// Apply pre-flush column and modal container bounds to mounted/staged
/// route panes and activate or hide native `empty=` placeholder boxes in the current `turn`.
pub(super) fn apply_column_styles(
    plan: &Plan,
    state: &mut super::State,
    router_override: Option<&Value>,
    turn: &mut Turn<'_>,
    geom: ViewportGeometry,
) -> Result<(), CoreFault> {
    let Some(link) = state.router else {
        return Ok(());
    };
    (link.operations.columns)(plan, state, router_override, turn, geom)
}

pub(super) fn route_columns(
    plan: &Plan,
    state: &mut super::State,
    router_override: Option<&Value>,
    turn: &mut Turn<'_>,
    geom: ViewportGeometry,
) -> Result<(), CoreFault> {
    let has_splits = !plan.route_splits.is_empty();
    let has_modal_bounds = !state.split_saved_styles.modal_bounds.is_empty();
    let saved = &mut state.split_saved_styles.saved;
    saved.retain(|&slot, _| turn.layout_parent(slot).is_some());
    for (&slot, pane) in saved.iter_mut() {
        let previous = pane.overrides();
        if pane
            .changed_policy(turn, slot)
            .is_some_and(|policy| pane.set_owner(pane.owner, policy))
        {
            pane.apply(turn, slot, previous)?;
            turn.set_owner(slot, pane.owner, pane.container())?;
        } else if pane.owner.is_some() && pane.overwritten(turn, slot) {
            pane.apply(turn, slot, previous)?;
        }
    }
    let requests = &mut state.split_saved_styles.requests;
    if !has_splits
        && !has_modal_bounds
        && requests.is_none()
        && saved.values().all(|p| p.bounds.is_none())
    {
        return Ok(());
    }
    let Some(routes) = state.routes.as_ref() else {
        return Ok(());
    };
    let Some(router_value) = router_override.or_else(|| {
        plan.router
            .and_then(|slot| state.graph.slots.get(slot.0 as usize).map(|s| &s.value))
    }) else {
        return Ok(());
    };
    let Some(router) = routes.router(router_value) else {
        return Ok(());
    };
    // Read the staged key and presentation together. Layout and publication
    // must agree on which visit owns each set of modal bounds.
    use crate::vocab::PropId;
    let sites = turn.split_sites(
        PropId::NavigationSplit as u16,
        PropId::NavigationPresentation as u16,
    );
    if let Some(map) = requests {
        map.clear();
        for &(slot, visit) in &sites.keyed {
            if let Some(text) = sites.presentations.get(&slot) {
                let request = match text.try_string()?.as_str() {
                    "modal" => StackPresentation::Sheet,
                    "push" => StackPresentation::Push,
                    "fullscreen" => StackPresentation::FullScreen,
                    _ => continue,
                };
                map.insert(visit, request);
            }
        }
    }
    let projected = project_stacks_with_presentation_requests(
        &routes.table,
        &router,
        routes.presentations(),
        routes.splits(),
        geom,
        |visit| requests.as_ref()?.get(&visit).copied(),
    );
    // Drop stale modal_bounds entries whose modal_group is no longer projected on the router,
    // even if the outlet is temporarily unmounted.
    let active_groups: alloc::collections::BTreeSet<u32> = projected
        .iter()
        .filter_map(|item| {
            item.modal_group
                .map(|g| u32::try_from(g.saturating_add(1)).unwrap_or(u32::MAX))
        })
        .collect();
    state
        .split_saved_styles
        .modal_bounds
        .retain(|group, _| active_groups.contains(group));

    if sites.outlets.is_empty() || (sites.keyed.is_empty() && sites.placeholders.is_empty()) {
        return Ok(());
    }
    // Only panes strictly nested inside an outlet (`NavigationBack`) participate in column/modal bounds layout.
    let mut outlet_keyed: Vec<(SlotId, u64, SlotId)> = Vec::new();
    for &(slot, visit) in &sites.keyed {
        if let Some(outlet) = enclosing_outlet(turn, slot, &sites.outlets) {
            outlet_keyed.push((slot, visit, outlet));
        }
    }
    let mut outlet_placeholders: Vec<(SlotId, SlotId)> = Vec::new();
    for &slot in &sites.placeholders {
        if let Some(outlet) = enclosing_outlet(turn, slot, &sites.outlets) {
            outlet_placeholders.push((slot, outlet));
        }
    }
    if outlet_keyed.is_empty() && outlet_placeholders.is_empty() {
        return Ok(());
    }

    let mut visit_bounds = BTreeMap::<u64, Option<PaneBounds>>::new();
    for item in &projected {
        if let Some(group) = item.modal_group {
            let wire_group = u32::try_from(group.saturating_add(1)).unwrap_or(u32::MAX);
            let fit_content = item.presentation == StackPresentation::Sheet
                && route_uses_fit_content_detent(plan, item.route);
            let modal_size =
                state
                    .split_saved_styles
                    .modal_bounds
                    .get(&wire_group)
                    .map(|&(w, h)| PaneBounds {
                        left: 0,
                        width: w,
                        height: (!fit_content).then_some(h),
                    });
            visit_bounds.insert(item.visit_id, modal_size);
        }
    }

    let mut placeholder_bounds = None;
    let mut compact = None;
    if has_splits {
        let primary_outlet = outlet_keyed
            .first()
            .map(|(_, _, o)| *o)
            .or_else(|| outlet_placeholders.first().map(|(_, o)| *o))
            .unwrap_or(sites.outlets[0]);
        let (mut outlet_x, mut outlet_w) = (0u32, geom.width_px);
        let mut outlet_units = None;
        let width = turn.inline_style_value(primary_outlet, StylePropId::WIDTH);
        let auto = matches!(
            width,
            None | Some(
                StyleOperand::Value(StyleValue::Auto) | StyleOperand::Implied(StyleValue::Auto)
            )
        );
        let fills = turn.layout_fills_root(primary_outlet)
            && (auto || width == Some(StyleOperand::Value(StyleValue::Percent(10_000))))
            && turn
                .inline_style_value(primary_outlet, StylePropId::MAX_WIDTH)
                .is_none()
            && turn
                .inline_style_value(primary_outlet, StylePropId::MIN_WIDTH)
                .is_none();
        if !fills {
            if let Ok(rect) = turn.layout_rect(primary_outlet) {
                // A fitted outlet can depend on its own readers. Only an
                // independently sized outlet supplies a compact query axis.
                // Keep subpixels and zero even though projection rounds.
                outlet_units = (!auto).then_some(rect.width.max(0));
                let w = u32::try_from((rect.width / 64).max(0)).unwrap_or(0);
                let x = u32::try_from((rect.x / 64).max(0)).unwrap_or(0);
                if w > 0 {
                    outlet_x = x;
                    outlet_w = w;
                }
            }
        }
        let rtl = turn.is_rtl(primary_outlet);
        let active = active_split_layout(
            &router,
            &projected,
            routes.splits(),
            geom,
            outlet_x,
            outlet_w,
            rtl,
            !outlet_placeholders.is_empty(),
        );
        if active.columns.len() == 1 {
            // A compact pane keeps its authored layout. Only its container
            // units need the width of a constrained navigation outlet.
            compact = outlet_units.map(|w| (primary_outlet, w));
        } else if active.columns.len() > 1 {
            for item in &projected[active.active_start..active.active_end] {
                if item.modal_group.is_none() {
                    let bounds = active
                        .columns
                        .get(usize::from(item.column))
                        .and_then(projected_bounds);
                    visit_bounds.insert(item.visit_id, bounds);
                }
            }
            placeholder_bounds = active.placeholder.and_then(|(_, col)| {
                active
                    .columns
                    .get(usize::from(col))
                    .and_then(projected_bounds)
            });
        }
    }

    let saved = &mut state.split_saved_styles.saved;
    for &(slot, visit, outlet) in &outlet_keyed {
        let bounds = visit_bounds.get(&visit).copied().flatten();
        let width = compact
            .filter(|(id, _)| *id == outlet && !visit_bounds.contains_key(&visit))
            .map(|(_, w)| w);
        set_pane_bounds(turn, saved, slot, bounds, width)?;
    }
    if has_splits || !outlet_placeholders.is_empty() {
        for &(slot, _) in &outlet_placeholders {
            set_placeholder_bounds(turn, saved, slot, placeholder_bounds)?;
        }
    }
    Ok(())
}
