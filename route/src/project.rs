//! O(V + R) live-stack structural projection with modal boundary splitting (LLP 1209 D1/D3).

use crate::{Router, Table};
use alloc::vec::Vec;

/// Presentation of a route row inside a live session stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StackPresentation {
    /// Ordinary push onto the enclosing stack (or active modal stack).
    #[default]
    Push,
    /// Sheet presentation starting a new modal stack over what sits beneath.
    Sheet,
    /// Full-screen modal presentation starting a new modal stack.
    FullScreen,
    /// Sheet on compact width classes, ordinary push on regular width classes (`LLP 1209` D1/D3).
    ModalOnCompact,
}

/// Host width class governing responsive presentations (`ModalOnCompact`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WidthClass {
    /// Phone / compact container: `ModalOnCompact` resolves to `Sheet`.
    #[default]
    Compact,
    /// Tablet / desktop regular container: `ModalOnCompact` resolves to `Push`.
    Regular,
}

/// Reserved high bit marking an active native `empty=` split placeholder `Entry`
/// (`LLP 1212.003` D1). Guaranteed strictly above `Router`'s `2^53 - 1` `VisitId` space
/// so real visits and placeholder sentinels never collide.
pub const PLACEHOLDER_VISIT_BIT: u64 = 1u64 << 63;

/// Physical vertical hinge bounding rectangle on a dual-screen foldable in logical px/pt
/// (`LLP 1212.003` D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HingeRect {
    /// Leading (physical left) X coordinate of the hinge in window coordinates.
    pub x_px: u32,
    /// Horizontal thickness of the hinge/fold seam in logical px/pt.
    pub width_px: u32,
}

/// Settled outlet-local column layout rectangle emitted by [`compute_column_rects`]
/// (`LLP 1212.003` D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnRect {
    /// Zero-based column ordinal (`0..=2`).
    pub column: u8,
    /// Outlet-local X offset of this column's frame.
    pub x_px: u32,
    /// Logical width of this column's containing block.
    pub width_px: u32,
    /// False when hidden on a 2-segment foldable showing columns 1 and 2 of a 3-pane split.
    pub visible: bool,
}

/// Continuous viewport geometry governing responsive modal and adaptive split projection
/// (`LLP 1212.000` D2, `LLP 1212.003` D1, `LLP 1245.000` S1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportGeometry {
    /// Logical viewport width in px/pt.
    pub width_px: u32,
    /// True on dual-screen vertical-split foldables (`horizontal-viewport-segments: 2`).
    pub dual_screen: bool,
    /// A compact host collapses automatic splits without changing the viewport.
    pub compact_split: bool,
    /// Optional physical vertical hinge rectangle in window coordinates (`None` when single-screen
    /// or normalized away from degenerate bounds). Note: `width_px == 0` with `x_px > 0`
    /// represents a zero-width separating crease (`LLP 1245.000` S1).
    pub hinge: Option<HingeRect>,
}

impl Default for ViewportGeometry {
    fn default() -> Self {
        Self::from_width_class(WidthClass::Compact)
    }
}

impl ViewportGeometry {
    /// Logical width threshold separating [`WidthClass::Compact`] and [`WidthClass::Regular`].
    pub const COMPACT_MAX_PX: u32 = 600;

    /// Construct viewport geometry from logical width and foldable posture (`hinge: None`).
    pub const fn new(width_px: u32, dual_screen: bool) -> Self {
        Self {
            width_px,
            dual_screen,
            compact_split: false,
            hinge: None,
        }
    }

    /// Construct viewport geometry with optional physical hinge bounds (`LLP 1212.003` D1).
    /// Degenerate inputs (`hinge_w == 0`, `hinge_x == 0`, or `hinge_x + hinge_w >= width_px`)
    /// normalize cleanly to `hinge: None` so no host ever produces a zero-width column.
    pub const fn with_hinge(width_px: u32, dual_screen: bool, hinge_x: u32, hinge_w: u32) -> Self {
        let hinge = if dual_screen
            && hinge_w > 0
            && hinge_x > 0
            && hinge_x.saturating_add(hinge_w) < width_px
        {
            Some(HingeRect {
                x_px: hinge_x,
                width_px: hinge_w,
            })
        } else {
            None
        };
        Self {
            hinge,
            ..Self::new(width_px, dual_screen)
        }
    }

    /// Construct viewport geometry from canonical vertical segment/crease bounds (`LLP 1245.000` S1).
    /// Supports both finite-width hinges (`hinge_w > 0`) and zero-width separating creases
    /// (`separating == true && hinge_w == 0 && 0 < hinge_x < width_px`).
    pub const fn with_separating_hinge(
        width_px: u32,
        dual_screen: bool,
        separating: bool,
        hinge_x: u32,
        hinge_w: u32,
    ) -> Self {
        let hinge = if dual_screen
            && (hinge_w > 0 || separating)
            && hinge_x > 0
            && hinge_x.saturating_add(hinge_w) < width_px
        {
            Some(HingeRect {
                x_px: hinge_x,
                width_px: hinge_w,
            })
        } else {
            None
        };
        Self {
            hinge,
            ..Self::new(width_px, dual_screen)
        }
    }

    /// Derive [`WidthClass`] deterministically (`Compact` iff `width_px < 600`).
    pub const fn width_class(self) -> WidthClass {
        if self.width_px < Self::COMPACT_MAX_PX {
            WidthClass::Compact
        } else {
            WidthClass::Regular
        }
    }

    /// Canonical geometry corresponding to a discrete [`WidthClass`].
    pub const fn from_width_class(width: WidthClass) -> Self {
        match width {
            WidthClass::Compact => Self::new(390, false),
            WidthClass::Regular => Self::new(1024, false),
        }
    }
}

/// Compute outlet-local `(x_px, width_px, visible)` rectangles for `1..=3` active split
/// columns (`LLP 1212.003` D1).
///
/// - `col_specs` contains one entry per active column (`Some(preferred_width)` for a split list
///   column, `None` for the trailing detail/placeholder column).
/// - On a 2-segment foldable with a valid vertical `hinge` intersecting `[outlet_x, outlet_x + outlet_width)`:
///   - 2 columns occupy the two physical segments (`col 0` leading, `col 1` trailing; RTL swaps
///     column-to-segment assignment without mirroring `hinge.x_px`).
///   - 3 columns hide column 0 (`visible: false`, matching Web `routeSplitFoldHide`) and assign
///     columns 1 and 2 to the two segments (swapped in RTL).
/// - On non-foldables (or degenerate hinge), each split list column takes its preferred width
///   (clamped so trailing columns keep positive width), and the trailing column takes the remainder
///   (mirrored in RTL).
pub fn compute_column_rects(
    outlet_x: u32,
    outlet_width: u32,
    col_specs: &[Option<u32>],
    geom: ViewportGeometry,
    rtl: bool,
) -> Vec<ColumnRect> {
    let n = col_specs.len().min(3);
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return alloc::vec![ColumnRect {
            column: 0,
            x_px: 0,
            width_px: outlet_width,
            visible: true,
        }];
    }
    // Intersect physical hinge (or zero-width separating crease) into outlet-local coordinates.
    let local_hinge = geom.hinge.and_then(|h| {
        let outlet_end = outlet_x.saturating_add(outlet_width);
        let hinge_end = h.x_px.saturating_add(h.width_px);
        if h.x_px > outlet_x && hinge_end < outlet_end {
            let left_w = h.x_px - outlet_x;
            let right_x = hinge_end - outlet_x;
            let right_w = outlet_width - right_x;
            (left_w > 0 && right_w > 0).then_some((left_w, right_x, right_w))
        } else {
            None
        }
    });
    if let Some((left_w, right_x, right_w)) = local_hinge {
        let (lead_x, lead_w, trail_x, trail_w) = if rtl {
            (right_x, right_w, 0, left_w)
        } else {
            (0, left_w, right_x, right_w)
        };
        if n == 2 {
            return alloc::vec![
                ColumnRect {
                    column: 0,
                    x_px: lead_x,
                    width_px: lead_w,
                    visible: true,
                },
                ColumnRect {
                    column: 1,
                    x_px: trail_x,
                    width_px: trail_w,
                    visible: true,
                },
            ];
        }
        return alloc::vec![
            ColumnRect {
                column: 0,
                x_px: 0,
                width_px: 0,
                visible: false,
            },
            ColumnRect {
                column: 1,
                x_px: lead_x,
                width_px: lead_w,
                visible: true,
            },
            ColumnRect {
                column: 2,
                x_px: trail_x,
                width_px: trail_w,
                visible: true,
            },
        ];
    }
    // Non-foldable multi-column allocation.
    let mut widths = [0u32; 3];
    let mut used = 0u32;
    for i in 0..n {
        if i + 1 == n {
            widths[i] = outlet_width.saturating_sub(used);
        } else {
            let remaining_after = (n - 1 - i) as u32;
            let max_for_col = outlet_width
                .saturating_sub(used)
                .saturating_sub(remaining_after);
            let preferred = col_specs[i].unwrap_or(320);
            let w = preferred.min(max_for_col);
            widths[i] = w;
            used = used.saturating_add(w);
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut cursor = 0u32;
    for i in 0..n {
        let w = widths[i];
        let x = if rtl {
            outlet_width.saturating_sub(cursor.saturating_add(w))
        } else {
            cursor
        };
        out.push(ColumnRect {
            column: i as u8,
            x_px: x,
            width_px: w,
            visible: true,
        });
        cursor = cursor.saturating_add(w);
    }
    out
}

/// Active split column rectangles and optional `empty=` placeholder placement for the
/// selected tab (`LLP 1212.003` D1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSplitLayout {
    /// Active column rectangles in outlet-local coordinates (`1..=3` entries).
    pub columns: Vec<ColumnRect>,
    /// Active `empty=` placeholder `(route_one_based, column_ordinal)` when the selected tab's
    /// topmost non-modal visit is an open split route at `column < 2` and no modal is presented.
    pub placeholder: Option<(u32, u8)>,
    /// Zero-based index into `projected` where the selected tab's visits start.
    pub active_start: usize,
    /// Exclusive index into `projected` where the selected tab's visits end.
    pub active_end: usize,
}

/// Derive active split column rectangles and placeholder placement from projected visits
/// (`LLP 1212.003` D1). Shared by pre-flush layout constraints, native `empty=` `Entry`
/// projection, and host multi-pane frame publication so all three agree identically.
#[allow(clippy::too_many_arguments)]
pub fn active_split_layout(
    router: &Router,
    projected: &[ProjectedVisit],
    splits: &[SplitSpec],
    geom: ViewportGeometry,
    outlet_x: u32,
    outlet_width: u32,
    rtl: bool,
    has_placeholder: bool,
) -> ActiveSplitLayout {
    let mut start = 0usize;
    let mut end = 0usize;
    for tab in &router.tabs {
        let len = tab.stack.len();
        if tab.name == router.tab {
            end = (start + len).min(projected.len());
            break;
        }
        start = start.saturating_add(len);
    }
    let active = if start < end {
        &projected[start..end]
    } else {
        &[]
    };
    let has_modal = active.iter().any(|p| p.modal_group.is_some());
    let mut max_col = 0u8;
    let mut col_specs: [Option<u32>; 3] = [None; 3];
    let mut top_base: Option<&ProjectedVisit> = None;
    for item in active {
        if item.modal_group.is_some() {
            continue;
        }
        top_base = Some(item);
        let col = item.column.min(2);
        max_col = max_col.max(col);
        if let Some(route_idx) = item.route.checked_sub(1) {
            if let Some(spec) = splits
                .iter()
                .find(|s| s.route == route_idx as usize && s.is_open(geom))
            {
                col_specs[col as usize] = Some(spec.width);
            }
        }
    }
    let mut placeholder = None;
    if !has_modal {
        if let Some(top) = top_base {
            if top.column < 2 {
                if let Some(route_idx) = top.route.checked_sub(1) {
                    if let Some(spec) = splits
                        .iter()
                        .find(|s| s.route == route_idx as usize && s.is_open(geom))
                    {
                        col_specs[top.column as usize] = Some(spec.width);
                        let next_col = top.column + 1;
                        max_col = max_col.max(next_col);
                        if has_placeholder {
                            placeholder = Some((top.route, next_col));
                        }
                    }
                }
            }
        }
    }
    let num_cols = (usize::from(max_col) + 1).min(3);
    let columns = compute_column_rects(outlet_x, outlet_width, &col_specs[..num_cols], geom, rtl);
    ActiveSplitLayout {
        columns,
        placeholder,
        active_start: start,
        active_end: end,
    }
}

/// Static adaptive split configuration attached to a declared parent route (`LLP 1212.000` D2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitSpec {
    /// Zero-based index into `table.routes`.
    pub route: usize,
    /// Preferred logical width of this route's column.
    pub width: u32,
    /// Authored width threshold in logical pixels, or zero for automatic placement.
    pub min_width: u32,
}

impl SplitSpec {
    /// Whether this split opens side-by-side at `geom`.
    pub const fn is_open(self, geom: ViewportGeometry) -> bool {
        geom.dual_screen
            || if self.min_width == 0 {
                !geom.compact_split && geom.width_px >= ViewportGeometry::COMPACT_MAX_PX
            } else {
                geom.width_px >= self.min_width
            }
    }
}

/// One projected live visit emitted by [`project_stacks`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectedVisit {
    /// Visit identity.
    pub visit_id: u64,
    /// One-based declared route index (0 when unmatched).
    pub route: u32,
    /// One-based selected tab index for visits on the selected tab's stack; 0 for inactive tabs.
    pub presented_stack: u32,
    /// Zero-based position within its presented group (column stack or modal stack).
    pub order: u32,
    /// Zero-based split column ordinal (`0..=2`); `0` for non-split and modal entries (`LLP 1212.000` D2).
    pub column: u8,
    /// `None` for the base stack; `Some(modal_root_visit_id)` for a modal root and its pushed descendants.
    pub modal_group: Option<u64>,
    /// Presentation of this visit row (`Push` for ordinary descendants even inside a modal group).
    pub presentation: StackPresentation,
    /// True only for the single topmost visit of the selected tab.
    pub is_top: bool,
    /// True for any visit covered by a later visit in its column, beneath a modal, or on an inactive tab.
    pub inert: bool,
}

fn is_descendant(table: &Table, ancestor: usize, mut route: usize) -> bool {
    for _ in 0..table.routes.len() {
        let Some(parent) = table.routes.get(route).and_then(|r| r.parent) else {
            return false;
        };
        if parent == ancestor {
            return true;
        }
        route = parent;
    }
    false
}

/// Fold the router's live tab stacks into O(V + R) projected rows without reordering session visits.
///
/// `presentations` maps each declared route index in `table.routes` to its [`StackPresentation`]
/// (defaulting to [`StackPresentation::Push`] when shorter than `table.routes`).
/// Resolves [`StackPresentation::ModalOnCompact`] using [`WidthClass::Compact`].
pub fn project_stacks(
    table: &Table,
    router: &Router,
    presentations: &[StackPresentation],
) -> Vec<ProjectedVisit> {
    project_stacks_for_width(table, router, presentations, WidthClass::Compact)
}

/// Fold the router's live tab stacks for an explicit [`WidthClass`] (`LLP 1212` D1/D3).
pub fn project_stacks_for_width(
    table: &Table,
    router: &Router,
    presentations: &[StackPresentation],
    width_class: WidthClass,
) -> Vec<ProjectedVisit> {
    project_stacks_for_viewport(
        table,
        router,
        presentations,
        &[],
        ViewportGeometry::from_width_class(width_class),
    )
}

/// Fold the router's live tab stacks for continuous [`ViewportGeometry`] and adaptive [`SplitSpec`]s
/// (`LLP 1212.000` D2). Resizing across breakpoints never mutates `router` or mints/retires `VisitId`s.
pub fn project_stacks_for_viewport(
    table: &Table,
    router: &Router,
    presentations: &[StackPresentation],
    splits: &[SplitSpec],
    geom: ViewportGeometry,
) -> Vec<ProjectedVisit> {
    project_stacks_with_presentation_requests(table, router, presentations, splits, geom, |_| None)
}

/// Resolve mounted pane overrides before grouping so a full-screen overlay retains
/// its presenter across compact-to-regular width changes.
pub fn project_stacks_with_presentation_requests(
    table: &Table,
    router: &Router,
    presentations: &[StackPresentation],
    splits: &[SplitSpec],
    geom: ViewportGeometry,
    mut requested: impl FnMut(u64) -> Option<StackPresentation>,
) -> Vec<ProjectedVisit> {
    let width_class = geom.width_class();
    let mut route_indices: alloc::collections::BTreeMap<&str, usize> =
        alloc::collections::BTreeMap::new();
    let mut selected_tab_index: u32 = 0;
    for (i, r) in table.routes.iter().enumerate() {
        route_indices.insert(r.name.as_str(), i);
        if r.tab && r.name == router.tab {
            selected_tab_index = i as u32 + 1;
        }
    }
    let total: usize = router.tabs.iter().map(|t| t.stack.len()).sum();
    let mut out = Vec::with_capacity(total);
    for tab in &router.tabs {
        let active = tab.name == router.tab;
        let tab_presented = if active { selected_tab_index } else { 0 };
        let last_idx = tab.stack.len().saturating_sub(1);
        let tab_start = out.len();
        let mut current_modal_group: Option<u64> = None;
        let mut modal_order: u32 = 0;
        let mut col: usize = 0;
        let mut col_owner: [Option<usize>; 3] = [None; 3];
        let mut col_order: [u32; 3] = [0; 3];
        let mut col_top_out_idx: [Option<usize>; 3] = [None; 3];
        let mut prev_base_route: Option<usize> = None;
        for (idx, visit) in tab.stack.iter().enumerate() {
            let route_idx = route_indices.get(visit.name.as_str()).copied();
            let route = route_idx.map_or(0, |i| i as u32 + 1);
            let raw_presentation = route_idx
                .and_then(|i| presentations.get(i).copied())
                .unwrap_or(StackPresentation::Push);
            let presentation = match raw_presentation {
                StackPresentation::ModalOnCompact => {
                    requested(visit.id).unwrap_or(match width_class {
                        WidthClass::Compact => StackPresentation::Sheet,
                        WidthClass::Regular => StackPresentation::Push,
                    })
                }
                StackPresentation::Sheet => requested(visit.id).unwrap_or(raw_presentation),
                other => other,
            };
            let starts_modal = matches!(
                presentation,
                StackPresentation::Sheet | StackPresentation::FullScreen
            );
            if starts_modal {
                current_modal_group = Some(visit.id);
                modal_order = 0;
            }
            let (visit_col, order) = if current_modal_group.is_some() {
                let ord = modal_order;
                modal_order += 1;
                (0u8, ord)
            } else {
                if let (Some(prev), Some(curr)) = (prev_base_route, route_idx) {
                    let prev_split = splits
                        .iter()
                        .find(|s| s.route == prev)
                        .copied()
                        .filter(|s| s.is_open(geom));
                    if prev_split.is_some()
                        && (col_owner[col].is_none() || col_owner[col] == Some(prev))
                        && is_descendant(table, prev, curr)
                    {
                        col_owner[col] = Some(prev);
                        col = (col + 1).min(2);
                    }
                }
                prev_base_route = route_idx;
                let ord = col_order[col];
                col_order[col] += 1;
                col_top_out_idx[col] = Some(out.len());
                (col as u8, ord)
            };
            let is_top = active && idx == last_idx;
            out.push(ProjectedVisit {
                visit_id: visit.id,
                route,
                presented_stack: tab_presented,
                order: if active { order } else { 0 },
                column: visit_col,
                modal_group: current_modal_group,
                presentation,
                is_top,
                inert: !is_top,
            });
        }
        // Split active partition law: when no modal group covers the selected tab,
        // the topmost visit of each populated split column is non-inert.
        if active && current_modal_group.is_none() {
            for top_idx in col_top_out_idx.into_iter().flatten() {
                if top_idx >= tab_start {
                    out[top_idx].inert = false;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{push, replace_entity, reset, Route};

    fn sample_table() -> Table {
        Table {
            routes: vec![
                Route {
                    name: "notes".into(),
                    pattern: "/".into(),
                    parent: None,
                    tab: true,
                    notfound: false,
                    allowed_values: None,
                },
                Route {
                    name: "note".into(),
                    pattern: "/notes/:id".into(),
                    parent: Some(0),
                    tab: false,
                    notfound: false,
                    allowed_values: None,
                },
                Route {
                    name: "newNote".into(),
                    pattern: "/compose".into(),
                    parent: Some(0),
                    tab: false,
                    notfound: false,
                    allowed_values: None,
                },
                Route {
                    name: "settings".into(),
                    pattern: "/settings".into(),
                    parent: None,
                    tab: true,
                    notfound: false,
                    allowed_values: None,
                },
            ],
        }
    }

    #[test]
    fn seeded_reset_clears_all_stacks_and_never_reuses_ids() {
        let t = sample_table();
        let (r, err) = Router::launch(&t, "/notes/1");
        assert!(err.is_none());
        let before_next = r.next;
        let old_ids: Vec<u64> = r
            .tabs
            .iter()
            .flat_map(|tab| tab.stack.iter().map(|e| e.id))
            .collect();

        // Refused reset leaves router completely unchanged.
        let (unchanged, refused) = reset(&t, r.clone(), "/unknown");
        assert!(refused.is_some());
        assert_eq!(unchanged, r);

        // Valid reset clears stacks and mints strictly fresh ids above before_next.
        let (fresh, err) = reset(&t, r, "/settings");
        assert!(err.is_none());
        assert_eq!(fresh.tab, "settings");
        assert!(fresh.next > before_next);
        for tab in &fresh.tabs {
            assert_eq!(tab.stack.len(), 1);
            for entry in &tab.stack {
                assert!(entry.id >= before_next);
                assert!(!old_ids.contains(&entry.id));
            }
        }
    }

    #[test]
    fn seeded_replace_entity_mints_on_entity_change_and_keeps_on_query_fragment() {
        let t = sample_table();
        let (r, _) = Router::launch(&t, "/notes/1?edit=false");
        let id1 = crate::top(&r).unwrap().id;
        let depth1 = crate::depth(&r);

        // Ordinary query-only and fragment-only changes keep VisitId.
        let (r_q, err) = replace_entity(&t, r.clone(), "/notes/1?edit=true#body", &[]);
        assert!(err.is_none());
        assert_eq!(crate::depth(&r_q), depth1);
        assert_eq!(crate::top(&r_q).unwrap().id, id1);
        assert_eq!(crate::top(&r_q).unwrap().fragment, "body");

        // Identity-marked query change mints a new VisitId at the same depth.
        let (r_idq, err) = replace_entity(&t, r_q.clone(), "/notes/1?edit=false", &["edit"]);
        assert!(err.is_none());
        assert_eq!(crate::depth(&r_idq), depth1);
        assert_ne!(crate::top(&r_idq).unwrap().id, id1);

        // Cross-entity path param change (/notes/1 -> /notes/2) mints a fresh VisitId.
        let id_before = crate::top(&r_idq).unwrap().id;
        let (r_other, err) = replace_entity(&t, r_idq, "/notes/2", &[]);
        assert!(err.is_none());
        assert_eq!(crate::depth(&r_other), depth1);
        assert!(crate::top(&r_other).unwrap().id > id_before);

        // Rooted launch at depth 1 (/notes/1) allows replacing to /notes/2 (same root route)
        // with a new VisitId, and refuses replacing to a different route (/compose).
        let (rooted, err) = Router::launch_rooted(&t, "/notes/1");
        assert!(err.is_none());
        let rooted_id = crate::top(&rooted).unwrap().id;
        let (rooted_2, err) = replace_entity(&t, rooted.clone(), "/notes/2", &[]);
        assert!(err.is_none());
        assert_eq!(crate::depth(&rooted_2), 1);
        assert_ne!(crate::top(&rooted_2).unwrap().id, rooted_id);
        let (_, refused) = replace_entity(&t, rooted, "/compose", &[]);
        assert!(refused.is_some());
    }

    #[test]
    fn seeded_project_stacks_splits_modal_groups_and_preserves_session_order() {
        let t = sample_table();
        let presentations = [
            StackPresentation::Push,
            StackPresentation::Push,
            StackPresentation::Sheet,
            StackPresentation::Push,
        ];
        let (r, _) = Router::launch(&t, "/notes/1");
        let (r, _) = push(&t, r, "/compose");
        let (r, _) = push(&t, r, "/notes/2");
        let rows = project_stacks(&t, &r, &presentations);

        // Notes tab has 4 visits (notes -> note(1) -> [sheet newNote -> note(2)]), Settings has 1.
        assert_eq!(rows.len(), 5);
        // Base stack: notes (order 0, None), note(1) (order 1, None).
        assert_eq!(
            (rows[0].modal_group, rows[0].order, rows[0].inert),
            (None, 0, true)
        );
        assert_eq!(
            (rows[1].modal_group, rows[1].order, rows[1].inert),
            (None, 1, true)
        );
        // Modal stack: newNote starts group = Some(its own visit_id) (order 0); note(2) inherits it (order 1, top).
        let modal_id = rows[2].visit_id;
        assert_eq!(rows[2].presentation, StackPresentation::Sheet);
        assert_eq!(
            (rows[2].modal_group, rows[2].order, rows[2].inert),
            (Some(modal_id), 0, true)
        );
        assert_eq!(rows[3].presentation, StackPresentation::Push);
        assert_eq!(
            (
                rows[3].modal_group,
                rows[3].order,
                rows[3].is_top,
                rows[3].inert
            ),
            (Some(modal_id), 1, true, false)
        );
        // Inactive tab visit has presented_stack == 0 and inert == true.
        assert_eq!((rows[4].presented_stack, rows[4].inert), (0, true));

        // Rooted sheet with visit_id == 0 must NOT collide with base stack (`None`).
        let (rooted_sheet, err) = Router::launch_rooted(&t, "/compose");
        assert!(err.is_none());
        assert_eq!(crate::top(&rooted_sheet).unwrap().id, 0);
        let sheet_rows = project_stacks(&t, &rooted_sheet, &presentations);
        assert_eq!(sheet_rows.len(), 1);
        assert_eq!(sheet_rows[0].visit_id, 0);
        assert_eq!(sheet_rows[0].modal_group, Some(0));
        assert_eq!(sheet_rows[0].presentation, StackPresentation::Sheet);
        assert!(sheet_rows[0].is_top);
    }

    #[test]
    fn sheet_requested_as_a_page_keeps_the_parent_sheet_and_its_back_stack() {
        let t = sample_table();
        let (r, _) = Router::launch(&t, "/");
        let (r, _) = push(&t, r, "/compose");
        let (r, _) = push(&t, r, "/notes/2");
        let child = crate::top(&r).unwrap().id;
        let presentations = [
            StackPresentation::Push,
            StackPresentation::Sheet,
            StackPresentation::Sheet,
            StackPresentation::Push,
        ];
        for width in [WidthClass::Compact, WidthClass::Regular] {
            let nested = project_stacks_for_width(&t, &r, &presentations, width);
            assert_ne!(nested[1].modal_group, nested[2].modal_group);
            let pages = project_stacks_with_presentation_requests(
                &t,
                &r,
                &presentations,
                &[],
                ViewportGeometry::from_width_class(width),
                |visit| (visit == child).then_some(StackPresentation::Push),
            );
            assert_eq!(pages[1].presentation, StackPresentation::Sheet);
            assert_eq!(pages[2].presentation, StackPresentation::Push);
            assert_eq!(pages[2].modal_group, Some(pages[1].visit_id));
            assert_eq!(pages[2].order, 1);
        }
    }

    #[test]
    fn fullscreen_offer_retains_its_presenter_when_unfolding() {
        let t = sample_table();
        let (r, _) = Router::launch(&t, "/");
        let (r, _) = push(&t, r, "/compose");
        let offer = crate::top(&r).unwrap().id;
        for width in [WidthClass::Compact, WidthClass::Regular] {
            let rows = project_stacks_with_presentation_requests(
                &t,
                &r,
                &[
                    StackPresentation::Push,
                    StackPresentation::Push,
                    StackPresentation::ModalOnCompact,
                    StackPresentation::Push,
                ],
                &[],
                ViewportGeometry::from_width_class(width),
                |id| (id == offer).then_some(StackPresentation::FullScreen),
            );
            assert_eq!(rows[0].modal_group, None);
            assert_eq!(rows[1].presentation, StackPresentation::FullScreen);
            assert_eq!(rows[1].modal_group, Some(offer));
        }
    }

    #[test]
    fn modal_on_compact_resolves_by_width_class() {
        let t = sample_table();
        let (r, err) = Router::launch(&t, "/");
        assert!(err.is_none());
        let (r, err) = push(&t, r, "/compose");
        assert!(err.is_none());
        let presentations = [
            StackPresentation::Push,
            StackPresentation::Push,
            StackPresentation::ModalOnCompact,
            StackPresentation::Push,
        ];
        let compact = project_stacks_for_width(&t, &r, &presentations, WidthClass::Compact);
        assert_eq!(compact[1].presentation, StackPresentation::Sheet);
        assert_eq!(compact[1].modal_group, Some(compact[1].visit_id));
        assert_eq!(compact[1].order, 0);

        let regular = project_stacks_for_width(&t, &r, &presentations, WidthClass::Regular);
        assert_eq!(regular[1].presentation, StackPresentation::Push);
        assert_eq!(regular[1].modal_group, None);
        assert_eq!(regular[1].order, 1);
    }

    #[test]
    fn context_query_seats_cold_open_on_context_tab() {
        let t = sample_table();
        // Default tab for `note` is `notes`. Opening with `_context=/settings` seats
        // `settings` underneath `note` on the `settings` tab!
        let (r, err) = Router::launch(&t, "/notes/42?_context=%2Fsettings");
        assert!(err.is_none(), "{err:?}");
        assert_eq!(r.tab, "settings");
        let s = crate::stack(&r);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].name, "settings");
        assert_eq!(s[0].url, "/settings");
        assert_eq!(s[1].name, "note");
        assert_eq!(s[1].url, "/notes/42?_context=%2Fsettings");
    }

    #[test]
    fn dismiss_group_pops_entire_modal_stack_atomically() {
        let t = sample_table();
        let presentations = [
            StackPresentation::Push,
            StackPresentation::Push,
            StackPresentation::Sheet,
            StackPresentation::Push,
        ];
        let (r, _) = Router::launch(&t, "/");
        let (r, _) = push(&t, r, "/notes/1");
        let (r, _) = push(&t, r, "/compose");
        let modal_root = crate::top(&r).unwrap().id;
        let (r, _) = push(&t, r, "/notes/2");
        assert_eq!(crate::stack(&r).len(), 4);

        // Single back pops only the top pushed child inside the sheet (group still exists).
        let (after_back, err) = crate::back(&t, r.clone());
        assert!(err.is_none());
        assert_eq!(crate::stack(&after_back).len(), 3);
        assert_eq!(crate::top(&after_back).unwrap().id, modal_root);

        // Atomic dismiss_group pops BOTH the modal root and its pushed child in one step.
        let (after_dismiss, err) = crate::dismiss_group(&t, r.clone(), modal_root);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(crate::stack(&after_dismiss).len(), 2);
        assert_eq!(crate::top(&after_dismiss).unwrap().url, "/notes/1");

        // Presentation-aware dismiss finds the modal root automatically.
        let (after_auto, err) = crate::dismiss(&t, r, &presentations, WidthClass::Compact);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(crate::stack(&after_auto).len(), 2);
        assert_eq!(crate::top(&after_auto).unwrap().url, "/notes/1");
    }

    #[test]
    fn adaptive_split_projects_two_and_three_columns_with_width_invariance_and_modal_domination() {
        let t = Table {
            routes: vec![
                Route {
                    name: "folders".into(),
                    pattern: "/".into(),
                    parent: None,
                    tab: true,
                    notfound: false,
                    allowed_values: None,
                },
                Route {
                    name: "folder".into(),
                    pattern: "/f/:fid".into(),
                    parent: Some(0),
                    tab: false,
                    notfound: false,
                    allowed_values: None,
                },
                Route {
                    name: "note".into(),
                    pattern: "/f/:fid/n/:id".into(),
                    parent: Some(1),
                    tab: false,
                    notfound: false,
                    allowed_values: None,
                },
                Route {
                    name: "compose".into(),
                    pattern: "/compose".into(),
                    parent: Some(0),
                    tab: false,
                    notfound: false,
                    allowed_values: None,
                },
            ],
        };
        let presentations = [
            StackPresentation::Push,
            StackPresentation::Push,
            StackPresentation::Push,
            StackPresentation::Sheet,
        ];
        let splits = [
            SplitSpec {
                route: 0,
                width: 240,
                min_width: 600,
            },
            SplitSpec {
                route: 1,
                width: 300,
                min_width: 960,
            },
        ];

        // 3-pane deep stack: [folders, folder(1), note(1, 2)]
        let (r, err) = Router::launch(&t, "/f/1/n/2");
        assert!(err.is_none());
        let ids: Vec<u64> = crate::stack(&r).iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), 3);

        // Compact (390px): single column 0, only top non-inert.
        let compact = project_stacks_for_viewport(
            &t,
            &r,
            &presentations,
            &splits,
            ViewportGeometry::new(390, false),
        );
        assert_eq!(compact.iter().map(|v| v.visit_id).collect::<Vec<_>>(), ids);
        assert_eq!(
            compact
                .iter()
                .map(|v| (v.column, v.order, v.inert, v.is_top))
                .collect::<Vec<_>>(),
            vec![
                (0, 0, true, false),
                (0, 1, true, false),
                (0, 2, false, true),
            ]
        );

        // 720px: first split (minWidth=600) open, second split (minWidth=960) closed -> 2 columns.
        let two_col = project_stacks_for_viewport(
            &t,
            &r,
            &presentations,
            &splits,
            ViewportGeometry::new(720, false),
        );
        assert_eq!(two_col.iter().map(|v| v.visit_id).collect::<Vec<_>>(), ids);
        assert_eq!(
            two_col
                .iter()
                .map(|v| (v.column, v.order, v.inert, v.is_top))
                .collect::<Vec<_>>(),
            vec![
                (0, 0, false, false),
                (1, 0, true, false),
                (1, 1, false, true),
            ]
        );

        // 1024px: both splits open -> 3 simultaneous non-inert columns, identical VisitIds.
        let three_col = project_stacks_for_viewport(
            &t,
            &r,
            &presentations,
            &splits,
            ViewportGeometry::new(1024, false),
        );
        assert_eq!(
            three_col.iter().map(|v| v.visit_id).collect::<Vec<_>>(),
            ids
        );
        assert_eq!(
            three_col
                .iter()
                .map(|v| (v.column, v.order, v.inert, v.is_top))
                .collect::<Vec<_>>(),
            vec![
                (0, 0, false, false),
                (1, 0, false, false),
                (2, 0, false, true),
            ]
        );

        // Narrow foldable (560px, dual_screen=true) opens splits across segments.
        let foldable = project_stacks_for_viewport(
            &t,
            &r,
            &presentations,
            &splits,
            ViewportGeometry::new(560, true),
        );
        assert_eq!(
            foldable.iter().map(|v| v.column).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );

        // Sibling push inside column 1 (W1 regression guard):
        // [folders, folder(1)] -> push("/f/2") MUST stay in column 1 (order=1), NOT column 2!
        let (r_sib, _) = Router::launch(&t, "/f/1");
        let (r_sib, _) = push(&t, r_sib, "/f/2");
        let sib = project_stacks_for_viewport(
            &t,
            &r_sib,
            &presentations,
            &[splits[0]],
            ViewportGeometry::new(1024, false),
        );
        assert_eq!(
            sib.iter()
                .map(|v| (v.column, v.order, v.inert))
                .collect::<Vec<_>>(),
            vec![(0, 0, false), (1, 0, true), (1, 1, false)]
        );

        // Modal scrim domination: sheet over split forces ALL base-stack columns inert=true.
        let (r_mod, _) = push(&t, r.clone(), "/compose");
        let modal = project_stacks_for_viewport(
            &t,
            &r_mod,
            &presentations,
            &splits,
            ViewportGeometry::new(1024, false),
        );
        assert_eq!(
            modal
                .iter()
                .map(|v| (v.column, v.modal_group.is_some(), v.inert))
                .collect::<Vec<_>>(),
            vec![
                (0, false, true),
                (1, false, true),
                (2, false, true),
                (0, true, false),
            ]
        );

        // Rooted secondary window at child route projects to column 0 (no split ancestor).
        let (r_root, err) = Router::launch_rooted(&t, "/f/1/n/2");
        assert!(err.is_none());
        let rooted = project_stacks_for_viewport(
            &t,
            &r_root,
            &presentations,
            &splits,
            ViewportGeometry::new(1024, false),
        );
        assert_eq!(rooted.len(), 1);
        assert_eq!(
            (rooted[0].column, rooted[0].order, rooted[0].inert),
            (0, 0, false)
        );
    }

    #[test]
    fn validate_restored_accepts_valid_router_and_refuses_seeded_corruptions() {
        let t = sample_table();
        let (r, err) = Router::launch(&t, "/notes/2");
        assert!(err.is_none());
        assert!(crate::validate_restored(&t, &r).is_ok());

        // Seed 1: entry.id >= next (VisitId collision hazard).
        let mut bad_next = r.clone();
        bad_next.next = bad_next.tabs[0].stack.last().unwrap().id;
        assert!(crate::validate_restored(&t, &bad_next).is_err());

        // Seed 2: duplicate VisitId across entries.
        let mut dup_id = r.clone();
        dup_id.tabs[0].stack[1].id = dup_id.tabs[0].stack[0].id;
        assert!(crate::validate_restored(&t, &dup_id).is_err());

        // Seed 3: non-canonical URL or mismatched route name.
        let mut bad_name = r.clone();
        bad_name.tabs[0].stack[1].name = "settings".into();
        assert!(crate::validate_restored(&t, &bad_name).is_err());
    }

    #[test]
    fn column_rects_respect_foldable_hinge_rtl_swap_3pane_hide_and_degenerate_normalization_1212_003(
    ) {
        // Degenerate (0, 0) or out-of-bounds hinge normalizes to None (never width-0 col 0!).
        let deg0 = ViewportGeometry::with_hinge(800, true, 0, 0);
        assert_eq!(deg0.hinge, None);
        let deg_end = ViewportGeometry::with_hinge(800, true, 780, 32);
        assert_eq!(deg_end.hinge, None);
        let rects_deg = compute_column_rects(0, 800, &[Some(260), None], deg0, false);
        assert_eq!(
            rects_deg,
            alloc::vec![
                ColumnRect {
                    column: 0,
                    x_px: 0,
                    width_px: 260,
                    visible: true
                },
                ColumnRect {
                    column: 1,
                    x_px: 260,
                    width_px: 540,
                    visible: true
                },
            ]
        );

        // Asymmetric vertical hinge at [400, 432) on an 860px foldable:
        // LTR: col 0 -> [0, 400), col 1 -> [432, 860) (width 428). Never overlaps [400, 432)!
        let fold = ViewportGeometry::with_hinge(860, true, 400, 32);
        assert_eq!(
            fold.hinge,
            Some(HingeRect {
                x_px: 400,
                width_px: 32
            })
        );
        let ltr2 = compute_column_rects(0, 860, &[Some(260), None], fold, false);
        assert_eq!(
            ltr2,
            alloc::vec![
                ColumnRect {
                    column: 0,
                    x_px: 0,
                    width_px: 400,
                    visible: true
                },
                ColumnRect {
                    column: 1,
                    x_px: 432,
                    width_px: 428,
                    visible: true
                },
            ]
        );
        // RTL swaps column-to-segment assignment WITHOUT mirroring hinge.x!
        let rtl2 = compute_column_rects(0, 860, &[Some(260), None], fold, true);
        assert_eq!(
            rtl2,
            alloc::vec![
                ColumnRect {
                    column: 0,
                    x_px: 432,
                    width_px: 428,
                    visible: true
                },
                ColumnRect {
                    column: 1,
                    x_px: 0,
                    width_px: 400,
                    visible: true
                },
            ]
        );
        // 3-pane split on 2-segment foldable hides col 0 and places col 1 & col 2 on segments.
        let ltr3 = compute_column_rects(0, 860, &[Some(240), Some(300), None], fold, false);
        assert_eq!(
            ltr3,
            alloc::vec![
                ColumnRect {
                    column: 0,
                    x_px: 0,
                    width_px: 0,
                    visible: false
                },
                ColumnRect {
                    column: 1,
                    x_px: 0,
                    width_px: 400,
                    visible: true
                },
                ColumnRect {
                    column: 2,
                    x_px: 432,
                    width_px: 428,
                    visible: true
                },
            ]
        );
        // Outlet offset (e.g., 60px shell sidebar): hinge intersects into outlet-local coords.
        let shell_ltr = compute_column_rects(60, 800, &[Some(240), None], fold, false);
        assert_eq!(
            shell_ltr,
            alloc::vec![
                ColumnRect {
                    column: 0,
                    x_px: 0,
                    width_px: 340,
                    visible: true
                },
                ColumnRect {
                    column: 1,
                    x_px: 372,
                    width_px: 428,
                    visible: true
                },
            ]
        );
    }

    #[test]
    fn zero_width_separating_crease_splits_without_overlap_while_non_separating_falls_back() {
        // Zero-width separating crease at x=450 on 900px viewport splits into [0,450) and [450,900).
        let crease = ViewportGeometry::with_separating_hinge(900, true, true, 450, 0);
        assert_eq!(
            crease.hinge,
            Some(HingeRect {
                x_px: 450,
                width_px: 0
            })
        );
        let ltr = compute_column_rects(0, 900, &[Some(240), None], crease, false);
        assert_eq!(
            ltr,
            alloc::vec![
                ColumnRect {
                    column: 0,
                    x_px: 0,
                    width_px: 450,
                    visible: true
                },
                ColumnRect {
                    column: 1,
                    x_px: 450,
                    width_px: 450,
                    visible: true
                },
            ]
        );
        // Non-separating zero-width hinge normalizes to hinge=None (authored 240px split).
        let flat_crease = ViewportGeometry::with_separating_hinge(900, true, false, 450, 0);
        assert_eq!(flat_crease.hinge, None);
        let fallback = compute_column_rects(0, 900, &[Some(240), None], flat_crease, false);
        assert_eq!(
            fallback,
            alloc::vec![
                ColumnRect {
                    column: 0,
                    x_px: 0,
                    width_px: 240,
                    visible: true
                },
                ColumnRect {
                    column: 1,
                    x_px: 240,
                    width_px: 660,
                    visible: true
                },
            ]
        );
    }
}
