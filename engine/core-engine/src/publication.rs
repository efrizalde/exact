use super::*;
use crate::carried::remove_rows;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_core::scene_delta::{StringProperty, TextNode};
use exact_core::scene_names::{HostRow, NodeNumbers};
use exact_core::{style_ir::Display, SlotId};
use exact_core_plan::vocab::{NodeType, PropId};
use exact_core_plan::Site;
use exact_scene::{Font, Item, Kind, Node, Tables, Text, TextColour, TextStyle};

mod structure;

pub(super) struct Sites<const SELECT: u32> {
    authored: Vec<(Kind, Site)>,
    clips: Option<&'static exact_core_plan::ClipUnit>,
    #[cfg(exact_host_appkit)]
    pub(super) repeated:
        core::cell::RefCell<alloc::collections::BTreeMap<u32, Option<(Kind, Site)>>>,
    columns: Option<&'static exact_core_plan::ColumnLink>,
    #[cfg(exact_native)]
    native: Option<&'static exact_core_plan::native_tables::NativeTables>,
    #[cfg(exact_native)]
    presentation: exact_core_plan::presentation::Policies,
    pub roots: Vec<SlotId>,
    root_font: bool,
    pub(super) hidden_text: bool,
    pub stacking: bool,
    /// Development only: stacking inputs written into, or copied by a clone of, a
    /// retained map.
    pub(super) stacking_written: crate::stacking::Written,
    pub(super) plan: exact_core_plan::PlanRef,
    pub(super) keyboard_policy: core::cell::OnceCell<Option<KeyboardPolicy>>,
    #[cfg(feature = "development")]
    unsupported_colours: Vec<(u32, &'static str, String)>,
    pub back_guards: bool,
    pub drawn_bars: bool,
    uikit: bool,
    #[cfg(exact_canvas_images)]
    pub portable_symbols: bool,
    #[cfg(exact_native)]
    pub navigation: bool,
    #[cfg(exact_native)]
    pub dialogs: bool,
    #[cfg(exact_native)]
    pub submit: bool,
    #[cfg(exact_native)]
    pub native_views: bool,
    #[cfg(exact_native)]
    pub field_policy: bool,
    #[cfg(exact_native)]
    pub selectable_paragraphs: bool,
    #[cfg(not(exact_core_no_std))]
    pub focus_bubbles: bool,
    #[cfg(exact_native)]
    pub hover: bool,
    #[cfg(all(exact_native, any(exact_host_appkit, exact_key_routes)))]
    pub key_capture: bool,
    #[cfg(all(exact_native, any(exact_host_appkit, exact_key_routes)))]
    pub bubbling_keys: alloc::collections::BTreeSet<exact_plan::ActionsId>,
    #[cfg(all(exact_native, exact_host_appkit))]
    pointer: bool,
    #[cfg(exact_native)]
    pub snap: bool,
    #[cfg(exact_native)]
    pub reorder: bool,
    #[cfg(exact_native)]
    pub refresh: bool,
    /// Seed: an update in place fails after its first rebuilt row.
    #[cfg(test)]
    pub refuse_after_row: bool,
    /// Seed: a structural revision rebuilds every child of each changed parent.
    #[cfg(test)]
    pub rebuild_siblings: bool,
    /// Seed: a turn that checks the retained stacking inputs copies the whole map and
    /// drops the copy, still publishing the map it held.
    #[cfg(test)]
    pub copy_stacking: bool,
    #[cfg(test)]
    pub repeated_reads: core::cell::Cell<usize>,
    /// Seeds in the structural builder.
    #[cfg(test)]
    pub defects: Defects,
}

/// Defects a structural revision can be seeded with.
#[cfg(test)]
#[derive(Clone, Copy, Default)]
pub(super) struct Defects {
    /// It leaves the kept place of each row a splice moved.
    pub unshifted: bool,
    /// It keeps a removed row's entry in the published-row index.
    pub stale_index: bool,
    /// It splices each changed parent's children as one run.
    pub one_splice: bool,
    /// It numbers a parent's created children, and a created node's children, last to
    /// first.
    pub misnumbered: bool,
    /// It leaves the created nodes' side rows out of its revision and the kept tables.
    pub drop_fresh_side: bool,
}

pub(super) fn side<R: exact_scene::Side>(sides: &mut exact_scene::Sides, row: R) {
    insert(sides, row, String::new())
}
pub(super) fn insert<R: exact_scene::Side>(sides: &mut exact_scene::Sides, row: R, text: String) {
    R::of_mut(sides).insert(row.key(), (row, text));
}

/// The kind of a control whose plan sets no property word, as the kernel answers it.
pub(super) const UNNAMED_CONTROL: exact_schema::ControlKind = exact_schema::ControlKind::Checkbox;

impl<const SELECT: u32> Sites<SELECT> {
    pub fn new(
        shared: exact_core_plan::PlanRef,
        _uses: &exact_core_plan::Counts,
        links: exact_core_plan::Links,
    ) -> Result<Self, String> {
        let plan = &*shared;
        let stacking =
            SELECT & exact_core_plan::PAINT_ORDER != 0 && exact_core_plan::needs_paint_order(_uses);
        #[cfg(exact_core_no_std)]
        if stacking {
            return Err("paint order needs the kernel's stacking rules, which a product built without the standard library does not link; build the product with the standard library".into());
        }
        let hidden_text = SELECT & links.property_mask & exact_core_plan::HIDDEN_TEXT != 0
            && exact_core_plan::visibility::selected(_uses);
        let mut authored = Vec::new();
        let mut roots = Vec::new();
        for id in exact_core_plan::mount_order(plan, links.regions) {
            let s = Site::with_styles(plan, id, None, links.clips);
            if s.root {
                roots.push(SlotId::initial(authored.len() as u32));
            }
            authored.push(Self::kind(plan, s, None, hidden_text).map_err(fault)?);
        }
        #[cfg(not(exact_core_no_std))]
        let has = |key: &str| _uses.contains_key(key);
        #[cfg(not(exact_core_no_std))]
        let focus_bubbles = has("handlers.event.focusin") || has("handlers.event.focusout");
        #[cfg(exact_native)]
        let navigation =
            has("prop.navigationKey") || has("prop.navigationBar") || has("prop.navigationScroll");
        // Check for a missing bar during development. A release uses its own plan's links.
        #[cfg(exact_native)]
        debug_assert!(
            SELECT & exact_core_plan::NATIVE_BAR != 0 || !navigation,
            "prop.navigationKey: regenerate the product links with its bar"
        );
        Ok(Self {
            clips: links.clips,
            #[cfg(exact_host_appkit)]
            repeated: Default::default(),
            columns: links.columns,
            #[cfg(exact_native)]
            native: links.native,
            #[cfg(exact_native)]
            presentation: links
                .native
                .and_then(|n| n.presentation)
                .map(|resolve| resolve(plan))
                .unwrap_or_default(),
            authored,
            hidden_text,
            roots,
            root_font: SELECT & exact_core_plan::ROOT_FONT != 0
                && exact_core_plan::sets_root_font(_uses),
            stacking,
            stacking_written: Default::default(),
            plan: shared.clone(),
            keyboard_policy: Default::default(),
            #[cfg(feature = "development")]
            unsupported_colours: crate::border::unsupported_colours(plan),
            back_guards: false,
            drawn_bars: false,
            uikit: links.uikit_scene(),
            #[cfg(exact_canvas_images)]
            portable_symbols: false,
            #[cfg(exact_native)]
            navigation,
            #[cfg(exact_native)]
            dialogs: SELECT & exact_core_plan::PROPERTY_WORDS != 0
                && crate::native::needs_dialogs(plan),
            #[cfg(exact_native)]
            submit: false,
            #[cfg(exact_native)]
            native_views: has("node.NativeView"),
            #[cfg(exact_native)]
            selectable_paragraphs: links.publishes_selectable_text::<SELECT>(plan, _uses),
            #[cfg(not(exact_core_no_std))]
            focus_bubbles,
            #[cfg(exact_native)]
            field_policy: focus_bubbles
                || has("handlers.event.submit")
                || has("handlers.event.focus")
                || has("handlers.event.blur"),
            #[cfg(exact_native)]
            hover: false,
            #[cfg(all(exact_native, any(exact_host_appkit, exact_key_routes)))]
            key_capture: _uses.contains_key("handlers.event.keycapture"),
            #[cfg(all(exact_native, any(exact_host_appkit, exact_key_routes)))]
            bubbling_keys: exact_core_plan::bubbling_keys(plan),
            #[cfg(all(exact_native, exact_host_appkit))]
            pointer: crate::carried::uses_pointer(_uses),
            #[cfg(exact_native)]
            snap: links.native.is_some_and(|n| n.snap.is_some())
                && (has("style.scroll_snap_type") || has("style.scroll_snap_align")),
            #[cfg(exact_native)]
            reorder: crate::carried::uses_reorder(_uses),
            #[cfg(exact_native)]
            refresh: has("handlers.event.refresh") || has("prop.refreshing"),
            #[cfg(test)]
            refuse_after_row: false,
            #[cfg(test)]
            rebuild_siblings: false,
            #[cfg(test)]
            copy_stacking: false,
            #[cfg(test)]
            repeated_reads: Default::default(),
            #[cfg(test)]
            defects: Defects::default(),
        })
    }
    #[cfg(feature = "development")]
    pub(super) fn has_unsupported_colour(&self, decl: u32) -> bool {
        self.unsupported_colours.iter().any(|(d, _, _)| *d == decl)
    }
    pub(super) fn kind(
        plan: &Plan,
        s: Site,
        row: Option<&TextNode>,
        hidden_text: bool,
    ) -> Result<(Kind, Site), exact_core::CoreFault> {
        use exact_core::scene_delta::StringProperty::{RoleTokens, Value};
        let missing = exact_core::CoreFault::InvalidPlan;
        let ty = NodeType::from_wire(s.node_type).ok_or(missing)?;
        // Admission has proved each visibility binding hides an independent text leaf.
        if const { SELECT & exact_core_plan::HIDDEN_TEXT != 0 }
            && hidden_text
            && ty == NodeType::Text
            && exact_core_plan::visibility::at(plan, exact_plan::NodesId(s.declaration))
        {
            return Ok((Kind::Box, s));
        }
        // A plan that sets no property word authors no control type and no accessibility
        // role, so its nodes keep the implicit roles of their kinds and a product of one
        // links no table of control kinds. Admission refuses a bare `Control` on
        // `layout.control-metrics`; the native button it admits requires a `type` binding,
        // which is a property word.
        let control = if ty != NodeType::Control {
            None
        } else if SELECT & exact_core_plan::PROPERTY_WORDS != 0 {
            let property = |field| row.map_or(Ok(None), |r| r.properties.owned(field));
            let role = property(RoleTokens)?;
            let has_value = property(Value)?.is_some();
            exact_schema::ControlKind::from_parts(ty, s.control(plan), role.as_deref(), has_value)
        } else {
            Some(UNNAMED_CONTROL)
        };
        let kind = exact_scene::kind_of_schema(ty, control)
            .or_else(|| matches!(ty, NodeType::Image | NodeType::Head).then_some(Kind::Box))
            .ok_or(missing)?;
        Ok((kind, s))
    }
    /// A site's literal control type, read from the plan these sites were made from.
    pub(super) fn control(&self, site: Site) -> Option<&str> {
        site.control(&self.plan)
    }
    #[cfg(any(exact_canvas_images, not(exact_core_no_std)))]
    pub(super) fn button_caption(&self, core: &exact_core::CoreSession, row: &TextNode) -> bool {
        row.layout
            .and_then(|l| l.parent)
            .and_then(|p| self.site(core, p))
            .is_some_and(|(k, _)| k == Kind::Button)
    }

    #[cfg(any(exact_canvas_images, not(exact_core_no_std)))]
    pub(super) fn image_paint(
        &self,
        core: &exact_core::CoreSession,
        row: &TextNode,
        kind: u32,
        ink: Option<[u32; 2]>,
        tint: Option<exact_core_plan::paint::Tint>,
    ) -> Option<exact_core_plan::paint::Tint> {
        use exact_core_plan::paint::Tint;
        if kind != 2 {
            return tint;
        }
        let caption = self.button_caption(core, row);
        // Only a native button face accepts a symbol tint. With no tint,
        // leave the template image to the control, including its pressed state.
        if caption && tint != Some(Tint::Current) {
            tint
        } else {
            match row.layout {
                Some(l) if l.text.role_ink() && ink.is_some() => Some(Tint::Role(l.color as u8)),
                _ => ink.map(Tint::Pair),
            }
        }
    }

    pub(super) fn site(&self, core: &exact_core::CoreSession, id: SlotId) -> Option<(Kind, Site)> {
        self.authored.get(id.slot as usize).copied().or_else(|| {
            let declared = exact_plan::NodesId(core.declaration(id)?);
            if const { SELECT & exact_core_plan::WINDOWS != 0 }
                && declared.0 == exact_core_plan::lists::VIEW
            {
                return Some((
                    Kind::Box,
                    Site {
                        declaration: declared.0,
                        node_type: NodeType::View as u8,
                        ..Site::default()
                    },
                ));
            }
            self.repeated_site(declared)
        })
    }

    /// The whole projection; with `KEYED`, the index of keyed rows a structural revision
    /// reads is kept beside it.
    pub(super) fn project<const KEYED: bool>(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        entries: &routing::Entries,
        numbers: &mut NodeNumbers,
    ) -> Result<Projection, String> {
        let reader = core.reader();
        let mut tables = Tables {
            items: Vec::with_capacity(reader.len() as usize),
            roots: numbers
                .numbers(&reader, self.roots.iter().copied())
                .map_err(fault)?,
            ..Tables::default()
        };
        let mut rows = exact_core::scene_names::PublishedRows::default();
        let mut keyed = Keyed::default();
        let mut stacking = (const { SELECT & exact_core_plan::PAINT_ORDER != 0 } && self.stacking)
            .then(crate::stacking::Stacking::default);
        let mut stacking_inputs = crate::stacking::Retained::new(&self.stacking_written);
        tables.sides.entries.clone_from(&entries.rows);
        #[cfg(exact_native)]
        let mut navigation = self
            .navigation
            .then(|| crate::native::Navigation::new(&self.plan, self.drawn_bars));
        #[cfg(exact_native)]
        let mut dialogs = crate::native::Dialogs::default();
        #[cfg(exact_native)]
        let native_links = self.native.copied();
        #[cfg(exact_native)]
        let mut snap_nodes: Vec<(SlotId, u32, u8, [f32; 4], Option<SlotId>)> = Vec::new();
        for record in numbers.walk(&reader, &self.roots, !entries.rows.is_empty()) {
            let host = record.map_err(fault)?;
            let row_key = host.key.or_else(|| {
                is_split_placeholder(&host.row).then_some(exact_route::PLACEHOLDER_VISIT_BIT)
            });
            if KEYED {
                keyed.walked_with_key(&host, row_key);
            }
            rows.insert(host.row.id, tables.items.len());
            if let Some((outlet, key)) = host.outlet.zip(row_key) {
                if key == exact_route::PLACEHOLDER_VISIT_BIT {
                    for (&visit, (entry, _)) in tables.sides.entries.iter_mut() {
                        if visit & exact_route::PLACEHOLDER_VISIT_BIT != 0 && entry.node == 0 {
                            entry.node = host.node;
                            entry.outlet = outlet;
                        }
                    }
                } else if let Some((entry, _)) = tables.sides.entries.get_mut(&key) {
                    if entry.node == 0 {
                        entry.node = host.node;
                        entry.outlet = outlet;
                    }
                }
            }
            #[cfg(exact_native)]
            if let Some(tree) = &mut navigation {
                let (_, site) = self.site(core, host.row.id).ok_or("missing mounted site")?;
                tree.node(&host, site, &self.plan)?;
            }
            #[cfg(exact_native)]
            if SELECT & exact_core_plan::PROPERTY_WORDS != 0 && self.dialogs {
                dialogs.visit(&host, self.has_press(core, host.row.id), native_links)?;
            }
            if SELECT & exact_core_plan::PAINT_ORDER != 0 {
                if let Some(stacking) = &mut stacking {
                    let (kind, site) =
                        self.site(core, host.row.id).ok_or("missing mounted site")?;
                    let inputs = Self::stacking_inputs(core, &host.row, kind, site);
                    if crate::stacking::can_change(&self.plan, site) {
                        stacking_inputs.insert(host.row.id, inputs);
                    }
                    stacking.visit(host.node, inputs);
                }
            }
            #[cfg(exact_native)]
            if self.snap && native_links.and_then(|t| t.snap).is_some() {
                let snap = core.reader_extended(host.row.id).map_or(0, |e| e.snap);
                if snap != 0 {
                    snap_nodes.push((
                        host.row.id,
                        host.node,
                        snap,
                        core.host_frame(&host.row),
                        host.row.layout.and_then(|l| l.parent),
                    ));
                }
            }
            tables.items.push(self.row(core, host, &mut tables.sides)?);
            core.table_work().count(|c| c.sites_projected += 1);
        }
        if self.back_guards && !tables.sides.entries.is_empty() {
            structure::apply_back_guards(
                &reader,
                |n| numbers.id(n),
                |slot, allow_pop| self.guards_back(core, slot, allow_pop),
                &mut tables.sides.entries,
            );
        }
        #[cfg(exact_native)]
        if let Some(emit) = native_links.and_then(|t| t.snap) {
            for (slot, node, snap, frame, parent) in snap_nodes {
                let port = (snap >> 4 != 0)
                    .then(|| {
                        let (mut dx, mut dy) = (frame[0], frame[1]);
                        let mut at = parent;
                        while let Some(parent_id) = at {
                            let Some(parent_row) = reader.get(parent_id) else {
                                break;
                            };
                            let scrolls = self
                                .site(core, parent_id)
                                .is_some_and(|(k, _)| k.flags() & exact_scene::flag::SCROLLS != 0);
                            if scrolls {
                                let owner = numbers.held(parent_id)?;
                                let owner_type =
                                    core.reader_extended(parent_id).map_or(0, |e| e.snap & 0x0f);
                                return Some((owner, owner_type, [dx, dy]));
                            }
                            let parent_frame = core.host_frame(&parent_row);
                            dx += parent_frame[0];
                            dy += parent_frame[1];
                            at = parent_row.layout.and_then(|l| l.parent);
                        }
                        None
                    })
                    .flatten();
                emit(core, slot, node, snap, frame, port, &mut tables.sides);
            }
        }
        #[cfg(exact_native)]
        if let Some(tree) = &mut navigation {
            tree.publish(&reader, numbers, &mut tables.sides, &entries.pushed)?;
            self.publish_tab_bars(&reader, numbers, &mut tables);
        }
        #[cfg(exact_native)]
        if SELECT & exact_core_plan::PROPERTY_WORDS != 0 && self.dialogs {
            dialogs.publish(&mut tables, native_links, numbers, &rows, &reader)?;
        }
        #[cfg(exact_native)]
        if self.reorder {
            crate::reorder::publish_reorder(
                core,
                &reader,
                numbers,
                |slot| self.site(core, slot),
                &mut tables.sides,
            );
        }
        if SELECT & exact_core_plan::PAINT_ORDER != 0 {
            if let Some(stacking) = stacking {
                stacking.publish(&mut tables, core);
            }
        }
        if tables.items.len() != reader.len() as usize {
            return Err("publish every core node in a rooted scene tree".into());
        }
        Ok(Projection {
            tables,
            rows,
            keyed,
            stacking_inputs: (!stacking_inputs.is_empty())
                .then(|| alloc::rc::Rc::new(stacking_inputs)),
            #[cfg(exact_native)]
            nav: navigation,
            #[cfg(exact_native)]
            dialogs,
        })
    }

    pub(super) fn keeps_stacking(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        last: &Projection,
        updates: &[TextNode],
    ) -> bool {
        #[cfg(test)]
        if self.copy_stacking {
            drop(last.stacking_inputs.as_deref().cloned());
        }
        !(const { SELECT & exact_core_plan::PAINT_ORDER != 0 } && self.stacking)
            || last.stacking_inputs.as_ref().is_none_or(|inputs| {
                updates.iter().all(|row| {
                    inputs.get(&row.id).is_none_or(|held| {
                        self.site(core, row.id).is_some_and(|(kind, site)| {
                            Self::stacking_inputs(core, row, kind, site) == *held
                        })
                    })
                })
            })
    }

    /// Whether a structural delta changes no node's paint-order contribution: none of the
    /// removed nodes carried an effective stacking input or paint-order row, every updated
    /// node keeps its stacking inputs, and every created node has neutral stacking inputs.
    /// Returns any created dynamic stacking-capable sites to record in `stacking_inputs`.
    pub(super) fn structure_keeps_stacking(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        last: &Projection,
        change: &exact_core::scene_delta::PendingChange,
        numbers: &NodeNumbers,
    ) -> Option<Vec<(SlotId, crate::stacking::Inputs)>> {
        if !(const { SELECT & exact_core_plan::PAINT_ORDER != 0 } && self.stacking) {
            return Some(Vec::new());
        }
        if !self.keeps_stacking(core, last, &change.updated) {
            return None;
        }
        for &id in &change.removed {
            if last
                .stacking_inputs
                .as_ref()
                .and_then(|inputs| inputs.get(&id))
                .is_some_and(|inputs| inputs.has_effect())
            {
                return None;
            }
            if numbers
                .held(id)
                .is_some_and(|n| last.tables.sides.stacking.contains_key(&u64::from(n)))
            {
                return None;
            }
        }
        let reader = core.reader();
        let mut fresh = Vec::new();
        for &id in &change.created {
            let row = reader.get(id)?;
            let (kind, site) = self.site(core, id)?;
            let inputs = Self::stacking_inputs(core, &row, kind, site);
            if inputs.has_effect() {
                return None;
            }
            if crate::stacking::can_change(&self.plan, site) {
                fresh.push((id, inputs));
            }
        }
        Some(fresh)
    }

    pub(super) fn update_stacking_inputs(
        &self,
        projection: &mut Projection,
        removed: &[SlotId],
        created: Vec<(SlotId, crate::stacking::Inputs)>,
    ) {
        if removed.is_empty() && created.is_empty() {
            return;
        }
        if let Some(rc) = &mut projection.stacking_inputs {
            let map = alloc::rc::Rc::make_mut(rc);
            for id in removed {
                map.remove(id);
            }
            for (id, inputs) in created {
                map.insert(id, inputs);
            }
            if map.is_empty() {
                projection.stacking_inputs = None;
            }
        } else if !created.is_empty() {
            let mut map = crate::stacking::Retained::new(&self.stacking_written);
            for (id, inputs) in created {
                map.insert(id, inputs);
            }
            projection.stacking_inputs = Some(alloc::rc::Rc::new(map));
        }
    }

    pub(super) fn stacking_inputs(
        core: &exact_core_plan::paint::Reader<'_>,
        row: &TextNode,
        kind: Kind,
        site: Site,
    ) -> crate::stacking::Inputs {
        let button = SELECT & exact_core_plan::CARRIED != 0
            && kind == Kind::Button
            && site.node_type == NodeType::Control as u8
            && crate::carried::button_policy(&row.properties);
        crate::stacking::Inputs::read(core, row, site, button)
    }

    fn keep_paint_order(&self, node: u32, held: &exact_scene::Sides, new: &mut exact_scene::Sides) {
        if const { SELECT & exact_core_plan::PAINT_ORDER != 0 } && self.stacking {
            let key = u64::from(node);
            if let Some(row) = held.stacking.get(&key) {
                new.stacking.insert(key, row.clone());
            }
        }
    }

    /// The last projection with only the rows the pending delta updates in place rebuilt.
    #[cfg(any(exact_native, test))]
    pub(super) fn update(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        numbers: &mut NodeNumbers,
        last: &Projection,
        updates: Vec<exact_core::scene_delta::TextNode>,
        entries: &routing::Entries,
    ) -> Result<Projection, String> {
        let _ = entries;
        let mut next = last.clone();
        core.table_work()
            .count(|c| c.bytes_copied += extent(&last.tables).1);
        let reader = core.reader();
        #[cfg(exact_tier2_text)]
        let updates = self.with_text_ancestors(core, updates);
        let changes = next.rows.changes(updates);
        for (at, row) in changes.map_err(fault)? {
            let node = numbers.number(&reader, row.id).map_err(fault)?;
            let children = core::mem::take(&mut next.tables.items[at].children);
            crate::carried::remove_rows(&mut next.tables.sides, node);
            let host = HostRow::update(node, row, children).map_err(fault)?;
            #[cfg(exact_native)]
            if let Some(nav) = &mut next.nav {
                let (_, site) = self.site(core, host.row.id).ok_or("missing mounted site")?;
                let update =
                    crate::native::Navigation::extract(node, &host.row, site, &self.plan, None)?;
                nav.apply(node, update);
            }
            #[cfg(exact_native)]
            if SELECT & exact_core_plan::PROPERTY_WORDS != 0 && self.dialogs {
                let pressed = self.has_press(core, host.row.id);
                next.dialogs.visit(&host, pressed, self.native.copied())?;
            }
            next.tables.items[at] = self.row(core, host, &mut next.tables.sides)?;
            self.keep_paint_order(node, &last.tables.sides, &mut next.tables.sides);
            core.table_work().count(|c| c.sites_projected += 1);
        }
        #[cfg(exact_native)]
        if let Some(nav) = &mut next.nav {
            nav.publish(&reader, numbers, &mut next.tables.sides, &entries.pushed)?;
            self.publish_tab_bars(&reader, numbers, &mut next.tables);
        }
        #[cfg(exact_native)]
        if SELECT & exact_core_plan::PROPERTY_WORDS != 0 && self.dialogs {
            next.dialogs.publish(
                &mut next.tables,
                self.native.copied(),
                numbers,
                &next.rows,
                &reader,
            )?;
        }
        Ok(next)
    }

    /// The rows the pending delta updates, rebuilt beside the last projection without
    /// changing it: each node's record and side rows that differ, ordered as the comparison
    /// of whole projections orders them. `None` for a row that decides or decided a visit's
    /// node or outlet: an entry's node or outlet, and where the product can edit nodes or
    /// change its route (`navigation`), a row with or held as having a key or back action.
    /// A product that can do neither has no visit a row can decide.
    pub(super) fn update_in_place(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        numbers: &NodeNumbers,
        last: &Projection,
        updates: Vec<exact_core::scene_delta::TextNode>,
        navigation: bool,
        #[cfg(exact_native)] scene: &exact_scene::Snapshot,
    ) -> Result<Option<Staged>, String> {
        #[cfg(all(exact_native, exact_tier2_text))]
        let updates = self.with_text_ancestors(core, updates);
        if !self.keeps_stacking(core, last, &updates) {
            return Ok(None);
        }
        let reader = core.reader();
        let changes = last.rows.changes(updates).map_err(fault)?;
        let mut staged = Staged {
            #[cfg(exact_native)]
            dialog_updates: Vec::new(),
            items: Vec::new(),
            rows: exact_scene::Sides::default(),
            removals: Vec::new(),
        };
        let mut fresh = exact_scene::Sides::default();
        for (at, row) in changes {
            let held = &last.tables.items[at];
            let node = held.node.node;
            // Only an existing mount can keep its number without staging a new one.
            if reader.number(row.id) != Some(node) || numbers.held(row.id) != Some(node) {
                return Ok(None);
            }
            // A keyed row, a back action or an entry's node is the structural builder's.
            let entries = &last.tables.sides.entries;
            if navigation && (navigates(&row) || last.keyed.holds(node))
                || entries
                    .values()
                    .any(|(e, _)| e.node == node || e.outlet == node)
            {
                return Ok(None);
            }
            // The record reads only whether the node has children; its children stay.
            let stand_in = held.children.first().map_or(Vec::new(), |&c| vec![c]);
            let host = HostRow::update(node, row, stand_in).map_err(fault)?;
            #[cfg(exact_native)]
            if self.dialogs {
                let entry = crate::native::Dialogs::entry(
                    &host,
                    self.has_press(core, host.row.id),
                    self.native.copied(),
                )?;
                if !last.dialogs.independent(scene, node, Some(&entry)) {
                    return Ok(None);
                }
                if let Some(menu) = last.dialogs.menu_for(scene, node, &entry) {
                    side(&mut fresh, menu);
                }
                staged.dialog_updates.push((node, entry));
            }
            let record = self.row(core, host, &mut fresh)?.node;
            core.table_work().count(|c| {
                c.sites_projected += 1;
                c.entries_compared += 1;
            });
            if record != held.node {
                // A changed record is published with its children, as the wire carries it.
                let children = held.children.clone();
                core.table_work()
                    .count(|c| c.bytes_copied += 4 * children.len() as u64);
                staged.items.push((
                    at,
                    Item {
                        node: record,
                        children,
                    },
                ));
            }
            let compared = crate::carried::diff_node_sides(
                u64::from(node),
                self.stacking,
                &last.tables.sides,
                &mut fresh,
                true,
                &mut staged.rows,
                &mut staged.removals,
            );
            core.table_work().count(|c| c.entries_compared += compared);
            #[cfg(test)]
            if self.refuse_after_row {
                return Err("seeded: refused after the first rebuilt row".into());
            }
        }
        // The comparison's order: items in preorder, removals by table, then key.
        staged.items.sort_by_key(|(at, _)| *at);
        helpers::sort_removals(&mut staged.removals);
        Ok(Some(staged))
    }

    /// One node's item and side rows.
    fn row(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        host: HostRow,
        sides: &mut exact_scene::Sides,
    ) -> Result<Item, String> {
        let (kind, site) = self.site(core, host.row.id).ok_or("missing mounted site")?;
        let kind = if site.node_type == NodeType::Control as u8 {
            Self::kind(&self.plan, site, Some(&host.row), self.hidden_text)
                .map_err(fault)?
                .0
        } else {
            kind
        };
        let (row, node) = (&host.row, host.node);
        #[cfg(all(exact_native, exact_scene_admission))]
        if kind == Kind::Head {
            if !host.children.is_empty() {
                return Err("a Head holds no children; move them out of the Head".into());
            }
            if let Some(title) = self.native.and_then(|rows| rows.title) {
                title(&row.properties, node, sides)?;
            }
            return Ok(Item {
                node: Node::new(node, host.generation, kind as u32, 0, 0., 0., 0., 0.),
                children: Vec::new(),
            });
        }
        if SELECT & exact_core_plan::PROPERTY_WORDS != 0 && row.properties.role().is_none() {
            if let Some(tokens) = row
                .properties
                .owned(StringProperty::RoleTokens)
                .map_err(fault)?
            {
                let img_without_images = !cfg!(any(exact_canvas_images, exact_vectors))
                    && tokens
                        .split_ascii_whitespace()
                        .any(|t| t.eq_ignore_ascii_case("img") || t.eq_ignore_ascii_case("image"));
                if !img_without_images {
                    return Err(format!(
                        "role `{tokens}` is not in scene/tables/scene.json; add it there"
                    ));
                }
            }
        }
        let frame = core.host_frame(row);
        let [x, y, width, height] = frame;
        let generation = if const { SELECT & exact_core_plan::WINDOWS != 0 } {
            core.list_generation(row.id).unwrap_or(host.generation)
        } else {
            host.generation
        };
        if const { SELECT & exact_core_plan::HIDDEN_TEXT != 0 }
            && kind == Kind::Box
            && site.node_type == NodeType::Text as u8
        {
            return Ok(Item {
                node: Node::new(
                    node,
                    generation,
                    kind as u32,
                    exact_scene::flag::AUTHOREDINERT,
                    x,
                    y,
                    width,
                    height,
                ),
                children: host.children,
            });
        }
        let extended = core.reader_extended(row.id);
        let paint = if SELECT & exact_core_plan::MOUNTED_STYLE != 0 {
            core.paint(site.declaration, row, [width, height])
        } else {
            None
        };
        #[cfg(exact_native)]
        {
            let mut site = site;
            site.placeholder_colour = paint.as_ref().and_then(|p| p.placeholder);
            let linked = self.native.copied();
            let dynamic_type = row.properties.carried().and_then(|set| {
                match set.get(exact_core_plan::vocab::PropId::Type as u16) {
                    Some(exact_core::scene_delta::columns::Value::Str(text)) => {
                        text.try_string().ok()
                    }
                    _ => None,
                }
            });
            let control = dynamic_type.as_deref().or_else(|| site.control(&self.plan));
            crate::native::field(sides, node, kind, site, control, row, linked)?;
            if let Some(edges) = extended.map(|e| e.field_insets).filter(|e| *e != [0; 4]) {
                let [top, right, bottom, left] = edges.map(|v| v as f32 / 64.0);
                side(
                    sides,
                    exact_scene::FieldInsets::new(node, top, right, bottom, left),
                );
            }
            if kind == Kind::Box && SELECT & exact_core_plan::STYLED != 0 {
                helpers::mount_view_reader(core, row.id, node, sides);
            }
            if let Some(tables) = linked {
                if let Some(viewport) = tables.viewport {
                    let root = self.roots.first() == Some(&row.id);
                    viewport(&row.properties, node, root, sides)?;
                }
                if let Some(effect) = tables.effect {
                    let disabled = SELECT & exact_core_plan::CARRIED != 0
                        && row.properties.flag(PropId::DisabledStyled as u16) == Some(true);
                    effect(
                        node,
                        paint.as_ref().and_then(|p| p.opacity),
                        extended.and_then(|e| e.interactive),
                        disabled,
                        sides,
                    );
                }
            }
        }
        let computed_style = (SELECT & exact_core_plan::STYLED != 0)
            .then(|| core.computed_style(row.id))
            .flatten();
        #[cfg(feature = "development")]
        if !self.unsupported_colours.is_empty() {
            if let Some((_, prop, raw)) = self
                .unsupported_colours
                .iter()
                .find(|(decl, _, _)| *decl == site.declaration)
            {
                return Err(format!(
                    "node {node} has an unsupported colour for {prop} ({raw:?}); add its colour record to the scene"
                ));
            }
        }
        if let Some(style) = computed_style.as_ref() {
            let symbol = cfg!(exact_canvas_images)
                && row
                    .properties
                    .string(StringProperty::ImageSource)
                    .is_some_and(|s| s.starts_with("symbol:"));
            let project = if SELECT & exact_core_plan::BORDERS != 0 {
                crate::border::paint::<true>
            } else {
                crate::border::paint::<false>
            };
            if let Some(paint) = project(
                sides,
                node,
                extended.map_or_else(Default::default, |e| e.border),
                style,
                paint.as_ref(),
                matches!(kind, Kind::Text | Kind::Field)
                    || (cfg!(exact_native) && kind == Kind::Button),
                symbol,
            )? {
                side(sides, paint);
            }
        }
        #[cfg(any(exact_apple_world, test))]
        if kind == Kind::Canvas {
            side(sides, exact_scene::Site::new(node, site.declaration));
        }
        #[cfg(exact_native)]
        let presentation = self
            .presentation
            .binary_search_by_key(&site.declaration, |(declaration, _)| *declaration)
            .map(|index| self.presentation[index].1)
            .unwrap_or_default();
        #[cfg(all(exact_native, any(exact_host_appkit, target_os = "ios")))]
        if presentation.grouped_edges != 0 {
            let mut record = exact_scene::Site::new(node, site.declaration);
            record.grouped_edges = presentation.grouped_edges;
            side(sides, record);
        }
        #[cfg(exact_native)]
        crate::native::present::<SELECT>(
            core,
            sides,
            [width, height],
            node,
            kind,
            row,
            computed_style.as_deref(),
            paint.as_ref(),
            presentation,
        )?;
        #[cfg(exact_native)]
        crate::input::input_scroll::placement_row::<SELECT>(sides, node, kind, core, row.id);
        #[cfg(all(exact_native, exact_scene_admission))]
        crate::native::record_colour_scope(sides, node, paint.as_ref());
        #[cfg(exact_canvas_images)]
        let tinted = kind == Kind::Image && paint.as_ref().is_some_and(|p| p.tint.is_some());
        #[cfg(not(exact_canvas_images))]
        let tinted = false;
        #[cfg(exact_native)]
        let has_material = SELECT & exact_core_plan::CARRIED != 0
            && if let Some(mat) = crate::carried::material_row(
                node,
                kind,
                &row.properties,
                computed_style.as_deref(),
                paint.as_ref().and_then(|p| p.glass_tint),
            ) {
                let isolates = mat.material != 0;
                side(sides, mat);
                isolates
            } else {
                false
            };
        #[cfg(not(exact_native))]
        let has_material = SELECT & exact_core_plan::CARRIED != 0
            && row.properties.carried().is_some_and(|c| {
                matches!(
                    c.get(exact_schema::PropId::BackgroundMaterial as u16),
                    Some(exact_core::scene_delta::columns::Value::Str(s))
                        if s.with_str(|w| exact_schema::MATERIALS.contains(&w))
                )
            });
        if !self.stacking {
            let button = SELECT & exact_core_plan::CARRIED != 0
                && kind == Kind::Button
                && site.node_type == NodeType::Control as u8
                && crate::carried::button_policy(&row.properties);
            if let Some((positioned, policy)) = row.paint_position_for(
                tinted || button || has_material || kind == Kind::Canvas,
                SELECT & exact_core_plan::PROPERTY_WORDS != 0,
            ) {
                let rank = i64::from(positioned || policy);
                side(
                    sides,
                    exact_scene::PaintOrder::new(node, rank, 0, policy.into()),
                );
            }
        }
        // A text whose paragraph resolves to right-to-left under a direction its author
        // wrote is flagged, as the current engine's walk flags it; a direction the compiler
        // implied authors nothing.
        let rtl = matches!(kind, Kind::Text | Kind::Field)
            && row.layout.is_some_and(|l| {
                l.text.directed() && l.direction == exact_core_plan::Direction::Rtl
            });
        #[cfg(all(exact_native, target_os = "ios"))]
        let rtl = rtl
            || (presentation.grouped_edges != 0
                && row
                    .layout
                    .is_some_and(|l| l.direction == exact_core_plan::Direction::Rtl));
        let indicators = match extended.map(|e| e.scrollbar_width()) {
            Some(1) => exact_scene::flag::SCROLLBARTHIN,
            Some(2) => exact_scene::flag::SCROLLBARHIDDEN,
            _ => 0,
        };
        let mut listeners = 0;
        if SELECT & exact_core_plan::SCROLL_ACTIONS != 0
            && kind == Kind::Scroll
            && site.declaration != exact_core_plan::lists::VIEW
        {
            let declaration = self.plan.node(exact_plan::NodesId(site.declaration));
            for id in declaration.handlers.iter() {
                match self.plan.handler(id).event {
                    exact_plan::EventKind::Scroll => listeners |= exact_scene::flag::SCROLLCHANGES,
                    exact_plan::EventKind::Scrollend => {
                        listeners |= exact_scene::flag::SCROLLCOMPLETION
                    }
                    _ => {}
                }
            }
        }
        let flags = kind.flags()
            | listeners
            | indicators
            | helpers::header_flags::<SELECT>(&self.plan, site, row)
            | if rtl { exact_scene::flag::LAYOUTRTL } else { 0 }
            | helpers::editor_flags(kind, row);
        #[cfg(exact_native)]
        let flags =
            if presentation.target && row.layout.is_some_and(|layout| layout.pinned_bottom()) {
                flags | exact_scene::flag::HEIGHTDRAGPINNEDBOTTOM
            } else {
                flags
            };
        #[cfg(exact_native)]
        let (mut flags, preview) = crate::submit::native_flags(self, core, site, row, flags);
        #[cfg(exact_native)]
        crate::native::publish_drop(node, &row.properties, sides, preview);
        #[cfg(exact_native)]
        let implicit_role = match row.properties.owned(StringProperty::Href).map_err(fault)? {
            Some(href) if !href.is_empty() => {
                crate::native::publish_drag_offer(node, &row.properties, sides, &self.plan, site)?;
                let external = !href.starts_with('/') || href.starts_with("//");
                if external && !crate::covered::valid_href_scheme(&href) {
                    return Err(format!(
                        "href `{href}` needs an absolute app path or URL; write a path starting / or include the URL scheme"
                    ));
                }
                let springload =
                    !external && row.properties.flag(PropId::Springload as u16) == Some(true);
                let link = exact_scene::Href::new(node, external.into(), springload.into());
                insert(sides, link, href);
                flags |= exact_scene::flag::PRESSABLE | exact_scene::flag::FOCUSABLE;
                Some(exact_scene::Role::Link as u32)
            }
            // An inline button retains its text kind for shaping. The shown
            // target still needs to accept presses on the run itself.
            #[cfg(target_os = "ios")]
            _ if SELECT & exact_core_plan::PROPERTY_WORDS != 0
                && kind == Kind::Text
                && site.press
                && row.properties.role() == Some(exact_scene::Role::Button as u32)
                && row
                    .layout
                    .and_then(|l| self.site(core, l.parent?))
                    .is_some_and(|(k, _)| k == Kind::Text) =>
            {
                flags |= exact_scene::flag::PRESSABLE | exact_scene::flag::FOCUSABLE;
                None
            }
            _ => crate::carried::separator_role(kind, &row.properties),
        };
        // A carried `focusable` or `disabled` is the node's flag, as the current engine's
        // walk reads the property, and a carried accessibility state is a bit of its
        // authored row; a product without carried columns reads none of them.
        let (flags, mut state) = match (SELECT & exact_core_plan::CARRIED != 0, self.columns) {
            (true, Some(columns)) => {
                let bits = [exact_scene::flag::FOCUSABLE, exact_scene::flag::DISABLED];
                let mut flags = (columns.flags)(&row.properties, flags, bits);
                if row.properties.flag(PropId::Inert as u16) == Some(true) {
                    flags |= exact_scene::flag::AUTHOREDINERT;
                }
                if row.properties.flag(PropId::Autofocus as u16) == Some(true) {
                    flags |= exact_scene::flag::AUTOFOCUS;
                }
                #[cfg(exact_canvas_images)]
                if kind == Kind::Image && crate::carried::image_is_lazy(&row.properties) {
                    flags |= exact_scene::flag::IMAGELAZY;
                }
                (flags, (columns.state)(&row.properties))
            }
            _ => (flags, (0, 0)),
        };
        #[cfg(exact_native)]
        if SELECT & exact_core_plan::CARRIED != 0 {
            if let Some(fc) =
                crate::carried::form_control_row(node, kind, &row.properties, &mut state)
            {
                side(sides, fc);
            }
            if let Some(chords) = crate::carried::shortcut_prop(&row.properties) {
                insert(sides, exact_scene::Shortcut::new(node), chords);
            }
        }
        #[cfg(exact_native)]
        self.publish_refresh(sides, node, kind, site.declaration, &row.properties);
        if row.layout.is_some_and(|l| l.display == Display::None) {
            state.0 |= exact_scene::state::DISPLAYNONE;
        }
        if kind == Kind::Progress && SELECT & exact_core_plan::PROPERTY_WORDS != 0 {
            state.0 &= !exact_scene::state::VALUED;
            state.1 = 0;
            if let Some(scaled) =
                crate::carried::progress_valued_state(&row.properties).map_err(fault)?
            {
                state.0 |= exact_scene::state::VALUED;
                state.1 = scaled;
            }
        }
        #[cfg(exact_native)]
        crate::native::press_feedback(sides, node, flags, paint.as_ref());
        let item = Node::new(node, generation, kind as u32, flags, x, y, width, height);
        if site.clips || flags & exact_scene::flag::SCROLLS != 0 {
            super::viewport::publish_overflow::<SELECT>(
                core,
                sides,
                &host,
                site.clips,
                extended,
                &item,
                computed_style.as_deref(),
            )?;
        }
        let fields = crate::carried::display_fields(row, kind).map_err(fault)?;
        #[cfg(exact_canvas_images)]
        if kind == Kind::Image {
            let resolve: fn(&str) -> &str = if self.portable_symbols {
                |s| s
            } else {
                exact_schema::apple_symbol_name
            };
            if let Some(image) = row.image(resolve).map_err(fault)? {
                let tint = self.image_paint(
                    core,
                    row,
                    image.kind,
                    image.tint,
                    paint.as_ref().and_then(|p| p.tint),
                );
                if let Some(layout) = row.layout.filter(|_| image.kind == 2) {
                    if layout.text.font() {
                        side(sides, Font::new(node, layout.text.size(layout.font_size)));
                    }
                    let weight = layout.text.scene_weight(false);
                    if weight != 0 {
                        side(
                            sides,
                            TextStyle {
                                node,
                                weight: weight.into(),
                                own_weight: layout.text.own_weight().into(),
                                ..Default::default()
                            },
                        );
                    }
                }
                insert(
                    sides,
                    exact_scene::ImageSource::new(node, image.kind),
                    image.source,
                );
                let fit = paint.as_ref().map_or(0, |p| p.object_fit);
                let (ink, tint) = match tint {
                    Some(exact_core_plan::paint::Tint::Role(id)) if image.kind == 2 => {
                        (u32::from(id), None)
                    }
                    Some(t) => (0, Some(crate::border::image_tint(sides, node, row, t)?)),
                    None => (0, None),
                };
                let extend = crate::carried::image_edges(row).map_err(fault)?;
                let (mode, colors) = paint
                    .as_ref()
                    .map(|p| p.symbol(image.kind))
                    .unwrap_or_default();
                if let Some(style) =
                    exact_scene::ImageStyle::for_image(node, fit, extend, tint, ink, mode, colors)
                {
                    side(sides, style);
                }
            }
        }
        #[cfg(exact_native)]
        if kind == Kind::WebView {
            use exact_core::scene_delta::columns::Value;
            if let Some(columns) = row.properties.carried() {
                if let Some(Value::Str(src)) = columns.get(PropId::Src as u16) {
                    insert(
                        sides,
                        exact_scene::WebViewSource::new(node),
                        src.try_string().map_err(fault)?,
                    );
                }
            }
        }
        #[cfg(exact_native)]
        if kind == Kind::Video {
            if let Some(video) = crate::carried::video_props(&row.properties) {
                let fit = paint.as_ref().map_or(0, |p| p.object_fit);
                insert(
                    sides,
                    exact_scene::VideoMedia::new(node, video.flags, fit),
                    video.src,
                );
            }
        }
        #[cfg(exact_native)]
        if let Some(payload) = crate::carried::native_view_payload(kind, &row.properties) {
            insert(sides, exact_scene::NativeViewData::new(node), payload);
        }
        #[cfg(exact_vectors)]
        if matches!(kind, Kind::Svg | Kind::SvgPart) {
            crate::border::project_vector_paint(
                &self.plan,
                sides,
                node,
                kind,
                site,
                row,
                paint.as_ref(),
                core,
                |id| self.site(core, id).map(|(_, s)| s),
            )?;
        }
        #[cfg(exact_native)]
        let fields = {
            let mut fields = fields;
            fields.role = fields.role.or(implicit_role);
            fields
        };
        let role = fields.authored_role(
            kind.role() as u32,
            kind.decorative_when_unnamed(),
            exact_scene::Role::None as u32,
        );
        // A node with a state and no authored role has its kind's role in the row.
        if role.is_some() || state.0 != 0 {
            let role = role.unwrap_or(kind.role() as u32);
            if helpers::custom_radio_group::<SELECT>(role, row) {
                state.0 |= exact_scene::state::CUSTOMRADIOGROUP;
            }
            side(
                sides,
                exact_scene::Authored::new(node, role, state.0, state.1),
            );
        }
        #[cfg(all(exact_native, exact_host_appkit))]
        if self.pointer {
            crate::carried::pointer_target(&self.plan, site, node, sides);
        }
        if let Some(label) = fields.label {
            insert(sides, exact_scene::Label::new(node), label);
        }
        #[cfg(exact_native)]
        if let Some(carried) = row.properties.carried() {
            use exact_core::scene_delta::columns::Value;
            #[cfg(exact_host_appkit)]
            crate::carried::keyboard_hints(carried.as_ref(), node, sides);
            if let Some(Value::Str(help)) = carried.get(PropId::Title as u16) {
                let help = help.try_string().map_err(fault)?;
                if !help.is_empty() {
                    insert(sides, exact_scene::AdvisoryTitle::new(node), help);
                }
            }
            let text = |id: PropId| {
                match carried.get(id as u16) {
                    Some(Value::Str(s)) => s.try_string().ok(),
                    _ => None,
                }
                .unwrap_or_default()
            };
            let menu_placement = text(PropId::MenuPlacement);
            let key_shortcuts = text(PropId::AccessibilityKeyShortcuts);
            if !menu_placement.is_empty() || !key_shortcuts.is_empty() {
                let title = sides
                    .labels
                    .get(&u64::from(node))
                    .map(|(_, s)| s.as_str())
                    .filter(|s| !s.is_empty())
                    .or_else(|| fields.text.as_deref().filter(|s| !s.is_empty()))
                    .unwrap_or("");
                let disabled = (item.flags & exact_scene::flag::DISABLED) != 0;
                use exact_scene::state::{CHECKED, PRESSED, SELECTED};
                let checked = state.0 & (CHECKED | PRESSED | SELECTED) != 0;
                let flags = u32::from(disabled) | (u32::from(checked) << 1);
                let spec = format!(
                    "{}:{}{}:{}{}:{}",
                    menu_placement.len(),
                    menu_placement,
                    key_shortcuts.len(),
                    key_shortcuts,
                    title.len(),
                    title
                );
                insert(sides, exact_scene::MenuCommand::new(node, flags), spec);
            }
        }
        if let Some((level, size, weight)) = fields.heading {
            side(sides, exact_scene::Heading::new(node, level, size, weight));
        }
        let is_markdown = kind == Kind::Text && crate::carried::markdown::<SELECT>(&row.properties);
        if let Some(mut text) = fields.text {
            if kind == Kind::Text {
                let transform = computed_style.as_deref().map_or(0, |s| s.text_transform());
                if transform != 0 {
                    text =
                        exact_core::style_ir::apply_text_transform(&text, transform).into_owned();
                }
                #[cfg(not(exact_core_no_std))]
                if is_markdown {
                    #[cfg(exact_mac_markdown)]
                    let displayed =
                        crate::carried::markdown::publish(&text, core, row.id, node, sides)?;
                    #[cfg(not(exact_mac_markdown))]
                    let displayed = crate::carried::markdown_text(&text);
                    text = displayed;
                }
                #[cfg(exact_typography)]
                if let Some(row) = extended {
                    let hyphens = crate::viewport::paragraph_hyphens(row.typography.hyphens);
                    text = hyphens.shown(text.into()).into_owned();
                }
            }
            let record = Text::new(node);
            #[cfg(exact_native)]
            let record = crate::submit::text_record(self, site, record);
            insert(sides, record, text);
        }
        #[cfg(exact_tier2_text)]
        if kind == Kind::Text {
            if let Some(wire) = core.glyph_lines(row.id) {
                insert(sides, exact_scene::GlyphLines::new(node, 0), wire);
            }
        }
        if let Some(text) = fields.typography {
            // Android draws text on a canvas and needs the size layout measured.
            // Native headings keep their own size, even with an app-defined root.
            let resolved = (cfg!(all(exact_native, target_os = "android")) && kind == Kind::Text)
                || (SELECT & exact_core_plan::ROOT_FONT != 0 && self.root_font);
            let size = text.font.or_else(|| {
                row.layout
                    .filter(|_| resolved && fields.heading.is_none())
                    .map(|layout| layout.text.size(layout.font_size))
            });
            if let Some(font) = size {
                side(sides, Font::new(node, font));
            }
            if let Some(color) = text.color {
                side(sides, TextColour::new(node, color[0], color[1]));
            }
            if text.weight != 0 || text.alignment != 0 || is_markdown || cfg!(exact_typography) {
                let style = TextStyle {
                    node,
                    alignment: text.alignment,
                    weight: text.weight,
                    own_weight: text.own_weight,
                    ..Default::default()
                };
                #[cfg(exact_typography)]
                let style = {
                    let typography = extended.map_or_else(Default::default, |row| row.typography);
                    let whitespace = exact_schema::WhiteSpace::from_wire(typography.whitespace)
                        .ok_or("publish a valid white-space operand")?;
                    TextStyle {
                        direction: text.direction,
                        clamp: typography.clamp,
                        hyphens: crate::viewport::paragraph_hyphens(typography.hyphens) as u32,
                        trim: typography.text_box_trim().into(),
                        edge: typography.text_box_edge().into(),
                        overflow: typography.overflow.into(),
                        spacing: f32::from_bits(typography.spacing),
                        decoration: extended.map_or(0, |row| row.decoration.into()),
                        slant: text.face.slant.into(),
                        numeric: text.face.numeric.into(),
                        family: text.face.family.into(),
                        whitespace: crate::viewport::text_white_space(
                            site.node_type == NodeType::TextInput as u8,
                            is_markdown,
                            whitespace,
                        ) as u32,
                        baseline: text.baseline,
                        line_height_set: text.has_line_height.into(),
                        line_height: text.line_height,
                        ..style
                    }
                };
                side(sides, style);
            }
        }
        Ok(Item {
            node: item,
            children: host.children,
        })
    }
}

/// The rows the pending delta rebuilds, held beside the last projection until the revision
/// they make is published.
pub(super) struct Staged {
    #[cfg(exact_native)]
    dialog_updates: Vec<(u32, crate::native::DialogEntry)>,
    /// The records that changed, in preorder, with their children.
    pub items: Vec<(usize, Item)>,
    pub rows: exact_scene::Sides,
    pub removals: Vec<exact_scene::Removal>,
}
impl Staged {
    /// Seed: leave out the last changed side row, from the revision and the projection.
    #[cfg(test)]
    pub(super) fn drop_last_row(&mut self) {
        struct Last<'a>(&'a mut exact_scene::Sides, bool);
        impl exact_scene::Visit for Last<'_> {
            fn side<R: exact_scene::Side>(&mut self) {
                if !self.1 {
                    self.1 = R::of_mut(self.0).pop_last().is_some();
                }
            }
        }
        exact_scene::each_side(&mut Last(&mut self.rows, false));
    }
    /// Install only the changed records, upserts, and removals into `last`.
    pub(super) fn install(
        self,
        last: &mut Projection,
        rows: exact_scene::Sides,
        removals: &[exact_scene::Removal],
    ) {
        #[cfg(exact_native)]
        for (node, entry) in self.dialog_updates {
            last.dialogs.apply(node, entry);
        }
        for (at, item) in self.items {
            last.tables.items[at].node = item.node;
        }
        for r in removals {
            crate::carried::remove_table_key(&mut last.tables.sides, r.table, r.key);
        }
        crate::carried::merge_sides(&mut last.tables.sides, rows);
    }
}

/// The last projection: its tables, each host node's place among their items, and the
/// rows that decide its navigation entries.
#[derive(Clone)]
pub(super) struct Projection {
    pub(super) rows: exact_core::scene_names::PublishedRows,
    pub tables: Tables,
    pub keyed: Keyed,
    pub(super) stacking_inputs: Option<alloc::rc::Rc<crate::stacking::Retained>>,
    #[cfg(exact_native)]
    pub nav: Option<crate::native::Navigation>,
    #[cfg(exact_native)]
    pub dialogs: crate::native::Dialogs,
}

#[cfg(exact_native)]
impl AsRef<Tables> for Projection {
    fn as_ref(&self) -> &Tables {
        &self.tables
    }
}

#[path = "publication_helpers.rs"]
mod helpers;
use helpers::fault;
pub(super) use helpers::{extent, is_split_placeholder, navigates, Keyed};
